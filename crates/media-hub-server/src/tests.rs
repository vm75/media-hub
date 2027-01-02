use crate::{
    api,
    config::{Account, Client, Config},
    state::App,
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use media_hub_core::portal_settings::PortalSettings;
use media_hub_library::Item;
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use tower::ServiceExt;

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

struct Fixture {
    dir: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "media-hub-a2-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self { dir }
    }
    fn account(&self, id: &str, mac: &str, url: &str) -> Account {
        use std::io::Write;
        let path = self.dir.join(format!("{id}.json"));
        let settings = PortalSettings {
            endpoint: url.into(),
            mac: mac.into(),
            profile: "Default".into(),
            ..Default::default()
        };
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(&path)
            .unwrap()
            .write_all(&serde_json::to_vec(&settings).unwrap())
            .unwrap();
        Account {
            id: id.into(),
            label: id.into(),
            settings: path,
            browser_media_origins: Vec::new(),
            local_libraries: Vec::new(),
        }
    }
    fn config(&self, url: &str) -> Config {
        Config {
            web_ui: None,
            listen: "127.0.0.1:0".parse().unwrap(),
            database: self.dir.join("library.sqlite"),
            accounts: vec![
                self.account("one", "02:00:00:00:00:01", url),
                self.account("two", "02:00:00:00:00:02", url),
            ],
            clients: vec![
                client("a", A, "one", "Alice"),
                client("b", B, "one", "Bob"),
                client("c", C, "two", "Alice"),
            ],
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn client(id: &str, token: &str, account: &str, profile: &str) -> Client {
    Client {
        id: id.into(),
        token: token.into(),
        account: account.into(),
        profile: profile.into(),
        profile_id: None,
        local_library: crate::config::LocalLibraryAccess::None,
    }
}

#[tokio::test]
async fn local_library_manager_selects_folder_and_edits_first_category() {
    let fixture=Fixture::new();
    let media=Fixture::new();
    let config=fixture.config("https://portal.example.invalid/stalker_portal/server/load.php");
    let app=App::new_for_test(config,None).unwrap();
    let router=api::router(app.clone());
    let (_,caps)=request(&router,"GET","/api/v1/capabilities",Some(A),None).await;
    assert_eq!(caps["local_categories"],true);
    app.store.run(|db|db.set_local_access("one","b",0)).await.unwrap();
    let mut path="/api/v1/local-library/folders".to_owned();
    let mut folder=String::new();
    for component in media.dir.iter().skip(1){
        let mut offset=0;
        loop{
            let sep=if path.contains('?'){"&"}else{"?"};
            let (st,res)=request(&router,"GET",&format!("{path}{sep}offset={offset}"),Some(A),None).await;
            assert_eq!(st,StatusCode::OK);
            if let Some(row)=res["items"].as_array().unwrap().iter().find(|r|r["name"]==component.to_str().unwrap()){
                folder=row["handle"].as_str().unwrap().to_string();
                path=format!("/api/v1/local-library/folders?handle={folder}");
                break;
            }
            assert_eq!(res["more"],true);
            offset+=100;
        }
    }
    let body=json!({"label":"Personal Tamil","kind":"movie","folder":folder});
    let url="/api/v1/local-library/roots";
    assert_eq!(request(&router,"POST",url,Some(B),Some(body.clone())).await.0,StatusCode::FORBIDDEN);
    let (status,data)=request(&router,"POST",url,Some(A),Some(body)).await;
    assert_eq!(status,StatusCode::OK);
    let id=data["id"].as_str().unwrap();
    for _ in 0..100 {
        let (_,roots)=request(&router,"GET",url,Some(A),None).await;
        if roots["items"][0]["state"]=="completed"{break;}
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let edit=format!("{url}/{id}");
    let rename=json!({"label":"Renamed","kind":"movie","revision":1});
    assert_eq!(request(&router,"PUT",&edit,Some(A),Some(rename.clone())).await.0,StatusCode::OK);
    assert_eq!(request(&router,"PUT",&edit,Some(A),Some(rename)).await.0,StatusCode::CONFLICT);
    assert_eq!(request(&router,"DELETE",&format!("{edit}?revision=2"),Some(A),None).await.0,StatusCode::OK);
    assert!(media.dir.is_dir());
    assert_eq!(request(&router,"GET",url,Some(A),None).await.1["items"],json!([]));
    app.stop().await;
}

#[tokio::test]
async fn local_library_read_and_manage_grants_scope_roots_and_scan_results() {
    let fixture = Fixture::new();
    let root = fixture.dir.join("films");
    let movie_dir = root.join("North Pier (2024)");
    fs::create_dir_all(&movie_dir).unwrap();
    let media_bytes: Vec<u8> = (0..1024).map(|i| (i % 251) as u8).collect();
    fs::write(movie_dir.join("North Pier (2024).mp4"), &media_bytes).unwrap();
    fs::write(movie_dir.join("poster.jpg"), b"\xff\xd8\xff\xe0posterdata").unwrap();
    let mut config =
        fixture.config("https://portal.example.invalid/stalker_portal/server/load.php");
    config.accounts[0]
        .local_libraries
        .push(crate::config::LocalLibraryRoot {
            id: "films".into(),
            label: "Family films".into(),
            kind: "movie".into(),
            path: root.clone(),
        });
    config.clients[0].local_library = crate::config::LocalLibraryAccess::Manage;
    let app = App::new_for_test(config, None).unwrap();
    let router = api::router(app.clone());

    let (status, roots) =
        request(&router, "GET", "/api/v1/local-library/roots", Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(roots["items"][0]["id"], "films");

    // Unknown root returns 404
    let (status, _) = request(
        &router,
        "POST",
        "/api/v1/local-library/roots/unknown/scan",
        Some(A),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Manager starts scan -> 202 and coalesces duplicate requests
    let (status, scan1) = request(
        &router,
        "POST",
        "/api/v1/local-library/roots/films/scan",
        Some(A),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let job_id = scan1["job"].as_str().unwrap().to_owned();
    assert!(!job_id.is_empty());

    // Wait briefly for the background worker to commit the persistent index.
    let mut catalog = json!({});
    for _ in 0..50 {
        let (st, body) = request(
            &router,
            "GET",
            "/api/v1/catalog?kind=movie&source=local&category=films",
            Some(A),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        if body["total"].as_u64() == Some(1) {
            catalog = body;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(catalog["total"], 1);
    assert_eq!(catalog["items"][0]["title"], "North Pier");
    assert_eq!(catalog["items"][0]["source"], "local");
    let movie_id = catalog["items"][0]["id"].as_str().unwrap().to_owned();

    // Details endpoint works without hitting portal.
    let (status, details) = request(
        &router,
        "GET",
        &format!("/api/v1/details?kind=movie&id={movie_id}&source=local"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(details["title"], "North Pier");
    assert_eq!(details["versions"].as_array().unwrap().len(), 1);

    // Authenticated local artwork returns image/jpeg.
    let art_req = Request::builder()
        .method("GET")
        .uri(format!("/api/v1/artwork?source=local&kind=movie&id={movie_id}&role=poster"))
        .header("authorization", format!("Bearer {A}"))
        .body(Body::empty())
        .unwrap();
    let art_res = router.clone().oneshot(art_req).await.unwrap();
    assert_eq!(art_res.status(), StatusCode::OK);
    assert_eq!(
        art_res.headers().get(axum::http::header::CONTENT_TYPE).unwrap(),
        "image/jpeg"
    );

    let (status,_) = request(&router,"PUT","/api/v1/favorites",Some(A),Some(json!({"source":"local","kind":"movie","id":movie_id,"value":true}))).await;
    assert_eq!(status,StatusCode::OK);
    let (_, starred)=request(&router,"GET","/api/v1/catalog?kind=movie&source=local&category=films",Some(A),None).await;
    assert_eq!(starred["items"][0]["favorite"],true);
    app.store.run(|db|db.set_local_access("one","a",2)).await.unwrap();
    let (status,_) = request(&router,"GET","/api/v1/local-library/folders",Some(A),None).await;
    assert_eq!(status,StatusCode::FORBIDDEN);

    for url in ["/api/v1/catalog?source=all&kind=movie&window=true","/api/v1/favorites?window=true","/api/v1/search?q=North&window=true"] {
        let (st,res)=request(&router,"GET",url,Some(A),None).await;
        assert_eq!(st,StatusCode::OK,"{url}");
        assert_eq!(res["items"][0]["source"],"local","{url}");
        assert_eq!(res["items"][0]["favorite"],true);
    }
    let (st,_)=request(&router,"PUT","/api/v1/watch?source=local",Some(A),Some(json!({"kind":"movie","id":movie_id,"watched":true}))).await;
    assert_eq!(st,StatusCode::OK);
    // Local movie playback start issues a saved/stream ticket without provider calls.
    let (status, play) = request(
        &router,
        "POST",
        "/api/v1/playback",
        Some(A),
        Some(json!({"source": "local", "kind": "movie", "id": movie_id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stream_url = play["url"].as_str().unwrap().to_owned();
    assert!(stream_url.starts_with("/api/v1/saved/stream/"));

    // 200 full body
    let full_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&stream_url)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(full_res.status(), StatusCode::OK);
    let full_bytes = axum::body::to_bytes(full_res.into_body(), 4096)
        .await
        .unwrap();
    assert_eq!(full_bytes.len(), 1024);
    assert_eq!(full_bytes.as_ref(), media_bytes.as_slice());

    // 206 partial bytes=10-19
    let partial_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&stream_url)
                .header(axum::http::header::RANGE, "bytes=10-19")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(partial_res.status(), StatusCode::PARTIAL_CONTENT);
    let partial_bytes = axum::body::to_bytes(partial_res.into_body(), 4096)
        .await
        .unwrap();
    assert_eq!(partial_bytes.len(), 10);
    assert_eq!(partial_bytes.as_ref(), &media_bytes[10..20]);

    // 416 unsatisfiable bytes=1024-
    let bad_range_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(&stream_url)
                .header(axum::http::header::RANGE, "bytes=1024-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_range_res.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    // Source media file untouched.
    assert_eq!(
        fs::read(movie_dir.join("North Pier (2024).mp4")).unwrap(),
        media_bytes
    );
    app.stop().await;
}

async fn request(
    router: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    profile_request(router, method, path, token, None, payload).await
}

async fn profile_request(
    router: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    profile: Option<i64>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    adult_request(router, method, path, token, profile, None, payload).await
}

async fn adult_request(
    router: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    profile: Option<i64>,
    adult: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    if let Some(profile) = profile {
        req = req.header("x-profile-id", profile.to_string());
    }
    if let Some(adult) = adult {
        req = req.header("x-adult-session", adult);
    }
    let body = if let Some(payload) = payload {
        req = req.header("content-type", "application/json");
        Body::from(payload.to_string())
    } else {
        Body::empty()
    };
    let response = router
        .clone()
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn catchup_channel_options_share_the_full_and_paged_projection() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let portal = &app.portals["one"];
    let account = portal.key.clone();
    let scope = portal.archive_scope();
    app.store
        .run(move |db| {
            db.category(&account, "live", "all", "All")?;
            let rows = [("a", "News 10", 10), ("b", "News 2", 2), ("c", "News 4", 4)].map(
                |(id, title, number)| Item {
                    id: id.into(),
                    kind: "live".into(),
                    parent: None,
                    title: title.into(),
                    raw: json!({"archive":true,"number":number}).to_string(),
                    added: None,
                },
            );
            db.merge_category(&account, "live", "all", &rows, true)?;
            db.set_archive_availability(&scope, "c", false)?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    let prefix = "/api/v1/catchup/channels";
    let options = "q=%20NEWS%20&sort=channel_number_desc&pin_favorites=false";
    let (status, page) = request(
        &router,
        "GET",
        &format!("{prefix}?{options}&window=true&limit=1&anchor=b"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["total"], 2);
    assert_eq!(page["anchor"], 1);
    assert_eq!(page["offset"], 1);
    assert_eq!(page["items"][0]["id"], "b");
    let revision = page["revision"].as_str().unwrap();
    let (status, first) = request(
        &router,
        "GET",
        &format!("{prefix}?{options}&window=true&limit=1&revision={revision}"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, full) = request(
        &router,
        "GET",
        &format!("{prefix}?{options}"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full["items"], json!([first["items"][0], page["items"][0]]));
    let (status, error) = request(
        &router,
        "GET",
        &format!("{prefix}?window=true&revision={revision}"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "catalog_revision_changed");
    for invalid in [
        "sort=updated".into(),
        "sort=recent_recent_name".into(),
        "pin_favorites=invalid".into(),
        format!("q={}", "%C3%A9".repeat(257)),
        format!("q={}", "%20".repeat(513)),
    ] {
        assert_eq!(
            request(
                &router,
                "GET",
                &format!("{prefix}?{invalid}"),
                Some(A),
                None
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (_, capabilities) = request(&router, "GET", "/api/v1/capabilities", Some(A), None).await;
    assert_eq!(capabilities["catchup_tools"], true);
    app.stop().await;
}

#[tokio::test]
async fn live_channel_cycling_wraps_within_the_sorted_category() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let account = app.portals["one"].key.clone();
    app.store
        .run(move |db| {
            for (category, channels) in [
                ("news", vec![("a", 3), ("b", 7)]),
                ("sports", vec![("c", 5)]),
            ] {
                db.category(&account, "live", category, category)?;
                let channels: Vec<_> = channels
                    .into_iter()
                    .map(|(id, number)| Item {
                        id: id.into(),
                        kind: "live".into(),
                        parent: None,
                        title: id.into(),
                        raw: json!({"number":number}).to_string(),
                        added: None,
                    })
                    .collect();
                db.merge_category(&account, "live", category, &channels, true)?;
            }
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    for (current, previous, expected) in [("a", false, "b"), ("b", false, "a"), ("b", true, "a")] {
        let path = format!("/api/v1/live/adjacent?category=news&sort=channel_number_desc&id={current}&previous={previous}");
        let (status, response) = request(&router, "GET", &path, Some(A), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["id"], expected);
    }
    app.stop().await;
}

#[tokio::test]
async fn authenticated_routes_isolate_accounts_profiles_and_redact_provider_data() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let key = app.portals["one"].key.clone();
    app.store
        .run(move |db| {
            db.category(&key, "movie", "category", "Movies")?;
            db.merge_category(
                &key,
                "movie",
                "category",
                &[Item {
                    id: "same-id".into(),
                    kind: "movie".into(),
                    parent: None,
                    title: "One movie".into(),
                    raw: r#"{"cmd":"https://private.invalid/secret"}"#.into(),
                    added: None,
                }],
                true,
            )?;
            db.category(&key, "series", "series-category", "Series")?;
            db.merge_category(
                &key,
                "series",
                "series-category",
                &[Item {
                    id: "catalog-show".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Show".into(),
                    raw: r#"{"movie_id":"show"}"#.into(),
                    added: None,
                }],
                true,
            )?;
            db.merge_series(
                &key,
                "show",
                &["one", "two"].map(|id| media_hub_library::EpisodeRecord {
                    season: "season".into(),
                    id: id.into(),
                    watch_id: json!(["show", "season", id]).to_string(),
                    title: id.into(),
                    season_order: 0,
                    episode_order: i64::from(id == "two"),
                }),
                true,
            )
        })
        .await
        .unwrap();
    let other = app.portals["two"].key.clone();
    app.store
        .run(move |db| {
            db.category(&other, "movie", "category", "Movies")?;
            db.merge_category(
                &other,
                "movie",
                "category",
                &[Item {
                    id: "same-id".into(),
                    kind: "movie".into(),
                    parent: None,
                    title: "Two movie".into(),
                    raw: "{}".into(),
                    added: None,
                }],
                true,
            )
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    let (status, health) = request(&router, "GET", "/api/v1/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        health,
        json!({"status":"ready","api":1,"version":env!("CARGO_PKG_VERSION")})
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/catalog?kind=movie", None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/portals/two/connection",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let path = "/api/v1/catalog?kind=movie";
    let (status, rows) = request(&router, "GET", path, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows["items"][0]["title"], "One movie");
    assert!(!rows.to_string().contains("private.invalid"));
    assert_eq!(
        request(&router, "GET", path, Some(C), None).await.1["items"][0]["title"],
        "Two movie"
    );
    let mut events = app.events.subscribe();
    let (status, _) = request(
        &router,
        "PUT",
        "/api/v1/watch",
        Some(A),
        Some(json!({"kind":"movie","id":"same-id","watched":true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let event = events.try_recv().unwrap();
    assert_eq!(event.topic, "watch");
    assert_eq!(json!(event)["item"], json!({"kind":"movie","id":"same-id"}));
    assert_eq!(event.account, "one");
    assert_eq!(event.profile, Some(app.authenticate(A).unwrap().profile));
    assert_eq!(
        request(&router, "GET", path, Some(A), None).await.1["items"][0]["watched"],
        true
    );
    assert_eq!(
        request(&router, "GET", path, Some(B), None).await.1["items"][0]["watched"],
        false
    );
    assert_eq!(
        request(&router, "GET", path, Some(C), None).await.1["items"][0]["watched"],
        false
    );
    let _ = request(
        &router,
        "PUT",
        "/api/v1/watch",
        Some(A),
        Some(json!({"kind":"movie","id":"unknown","watched":true})),
    )
    .await;
    assert!(events.try_recv().is_err());
    let episode = json!({"kind":"episode","id":"catalog-show","season":"season","episode":"two","watched":true});
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(C),
            Some(episode.clone())
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "PUT", "/api/v1/watch", Some(A), Some(episode))
            .await
            .0,
        StatusCode::OK
    );
    let series = "/api/v1/series?id=catalog-show";
    let marked = request(&router, "GET", series, Some(A), None).await.1;
    assert_eq!(marked["episodes"][0]["watched"], false);
    assert_eq!(marked["episodes"][1]["watched"], true);
    assert_eq!(
        request(&router, "GET", series, Some(B), None).await.1["episodes"][1]["watched"],
        false
    );
    let next_path = "/api/v1/history?view=next";
    assert_eq!(
        request(&router, "GET", next_path, Some(A), None).await.1,
        json!([])
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch-next",
            Some(A),
            Some(json!({"id":"catalog-show","action":"add"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    // The latest episode was watched, so the older gap stays out of Home.
    assert_eq!(
        request(&router, "GET", next_path, Some(A), None).await.1,
        json!([])
    );
    let tracking = "/api/v1/watch?kind=series&id=catalog-show";
    assert_eq!(
        request(&router, "GET", tracking, Some(A), None).await.1["watch_next_tracked"],
        true
    );
    assert_eq!(
        request(&router, "GET", tracking, Some(B), None).await.1["watch_next_tracked"],
        false
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(json!({"kind":"season","id":"catalog-show","season":"season","watched":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", series, Some(A), None).await.1["caught_up"],
        true
    );
    assert_eq!(
        request(&router, "GET", series, Some(B), None).await.1["caught_up"],
        false
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(json!({"kind":"series","id":"catalog-show","watched":false}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", series, Some(A), None).await.1["episodes"][1]["watched"],
        false
    );
    let next = request(&router, "GET", next_path, Some(A), None).await.1;
    assert_eq!(next[0]["item"]["kind"], "episode");
    assert_eq!(next[0]["episode"][2], "one");
    assert_eq!(next[0]["catalog_id"], "catalog-show");
    // Collection management is retired in the production API.
    assert_eq!(
        request(&router, "GET", "/api/v1/collections", Some(A), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // A single connection may create additional profiles, without acquiring another
    // administrator-provisioned profile or any profile on another portal.
    let (status, child) = request(
        &router,
        "POST",
        "/api/v1/profiles",
        Some(A),
        Some(json!({"name":"Guest"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let child_id = child["id"].as_i64().unwrap();
    assert_eq!(
        request(&router, "GET", "/api/v1/profiles", Some(A), None)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/profiles", Some(B), None)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for token in [B, C] {
        assert_eq!(
            profile_request(&router, "GET", path, Some(token), Some(child_id), None)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        profile_request(
            &router,
            "GET",
            path,
            Some(A),
            Some(app.authenticate(B).unwrap().profile),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        profile_request(&router, "GET", path, Some(A), Some(child_id), None)
            .await
            .1["items"][0]["watched"],
        false
    );
    assert_eq!(
        profile_request(
            &router,
            "GET",
            "/api/v1/history?view=next",
            Some(A),
            Some(child_id),
            None
        )
        .await
        .1,
        json!([])
    );
    assert_eq!(
        profile_request(
            &router,
            "PUT",
            "/api/v1/favorites",
            Some(A),
            Some(child_id),
            Some(json!({"kind":"movie","id":"same-id","value":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        profile_request(&router, "GET", path, Some(A), Some(child_id), None)
            .await
            .1["items"][0]["favorite"],
        true
    );
    assert_eq!(
        request(&router, "GET", path, Some(A), None).await.1["items"][0]["favorite"],
        false
    );
    assert_eq!(
        request(&router, "GET", path, Some(B), None).await.1["items"][0]["favorite"],
        false
    );
    assert_eq!(
        request(&router, "GET", path, Some(C), None).await.1["items"][0]["favorite"],
        false
    );
    assert_eq!(
        profile_request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(child_id),
            Some(json!({"kind":"movie","id":"same-id","watched":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let rename = format!("/api/v1/profiles/{child_id}");
    assert_eq!(
        request(
            &router,
            "PUT",
            &rename,
            Some(A),
            Some(json!({"name":"Family"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/profiles", Some(A), None)
            .await
            .1[1]["name"],
        "Family"
    );
    let base_id = app.authenticate(A).unwrap().profile;
    let base_path = format!("/api/v1/profiles/{base_id}");
    assert_eq!(
        request(
            &router,
            "PUT",
            &base_path,
            Some(B),
            Some(json!({"name":"Forbidden"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            &base_path,
            Some(A),
            Some(json!({"name":"Alice renamed"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/profiles", Some(A), None)
            .await
            .1[0]["name"],
        "Alice renamed"
    );
    assert_eq!(
        profile_request(
            &router,
            "PUT",
            "/api/v1/watch-next",
            Some(A),
            Some(child_id),
            Some(json!({"id":"catalog-show","action":"add"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        profile_request(
            &router,
            "GET",
            "/api/v1/history?view=next",
            Some(A),
            Some(child_id),
            None
        )
        .await
        .1
        .as_array()
        .unwrap()
        .len(),
        1
    );
    app.stop().await;
    drop(router);
    drop(app);
    // Reopen the same database through the existing migrations; watch persists.
    let db = media_hub_library::Library::open(fixture.dir.join("library.sqlite")).unwrap();
    let key = media_hub_library::portal_account_key(
        "http://127.0.0.1:9/stalker_portal/server/load.php",
        "02:00:00:00:00:01",
    );
    let restored = db.resolve_connection_profile(&key, "a", "Alice").unwrap();
    assert_eq!(restored.name, "Alice renamed");
    let profile = restored.id;
    assert_eq!(profile, base_id);
    assert_eq!(
        db.watch_state(profile, "movie", "same-id").unwrap(),
        Some((0, true))
    );
    assert_eq!(
        db.connection_profiles(&key, "a", profile).unwrap()[1].name,
        "Family"
    );
    assert_eq!(
        db.watch_state(child_id, "movie", "same-id").unwrap(),
        Some((0, true))
    );
}

#[tokio::test]
async fn refresh_uses_existing_provider_worker_and_keeps_committed_snapshot() {
    use axum::{extract::Query, routing::get, Json};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    let trace = Arc::new(Mutex::new(Vec::new()));
    let stalled = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Notify::new());
    let gate = (stalled.clone(), resume.clone());
    let seen = trace.clone();
    let fixture_router = Router::new().route("/stalker_portal/server/load.php", get(
        move |Query(query): Query<HashMap<String, String>>| {
            let seen = seen.clone();
            let gate = gate.clone();
            async move {
                let action = query["action"].as_str();
                seen.lock().unwrap().push(action.to_owned());
                if action == "get_movie_details" {
                    gate.0.notify_one();
                    gate.1.notified().await;
                }
                let js = match action {
                    "handshake" => json!({"token":"handshake-token","random":"fixture"}),
                    "get_profile" => json!({"token":"profile-token"}),
                    "get_categories" => json!([{"id":"4","title":"Movies"},{"id":"5","title":"Series"}]),
                    "get_genres" => json!([{"id":"6","title":"Live"}]),
                    "get_ordered_list" if query.get("fav").is_some_and(|v| v == "1") =>
                        json!({"total_items":2,"max_page_items":2,"data":[
                            {"id":"71","movie_id":"700","name":"Portal movie favourite","fav":1,"category_id":"4"},
                            {"id":"93","movie_id":"900","name":"Portal series favourite","is_series":1,"fav":1,"category_id":"5"}
                        ]}),
                    "get_ordered_list" if query.get("movie_id").is_some_and(|id| id == "9") && query.get("season_id").is_some_and(|id| id == "0") =>
                        json!({"total_items":1,"max_page_items":1,"data":[{"id":"91","season_id":"91","name":"Season 1","is_season":true}]}),
                    "get_ordered_list" if query.get("movie_id").is_some_and(|id| id == "9") && query.get("season_id").is_some_and(|id| id == "91") =>
                        json!({"total_items":1,"max_page_items":1,"data":[{"id":"92","episode_id":"92","name":"Episode 1","is_episode":true,"series_number":1}]}),
                    "get_ordered_list" if query.get("movie_id").is_some_and(|id| id == "90") => {
                        match (query["season_id"].as_str(), query["p"].as_str()) {
                            ("0", "1") => json!({"total_items":2,"max_page_items":1,"data":[{"id":"901","season_id":"901","name":"Season one","is_season":true}]}),
                            ("0", "2") => json!({"total_items":2,"max_page_items":1,"data":[{"id":"902","season_id":"902","name":"Season two","is_season":true}]}),
                            ("902", "1") => json!({"total_items":2,"max_page_items":1,"data":[{"id":"921","episode_id":"921","name":"Episode one","is_episode":true,"series_number":1}]}),
                            ("902", "2") => json!({"total_items":2,"max_page_items":1,"data":[{"id":"922","episode_id":"922","name":"Episode two","is_episode":true,"series_number":2}]}),
                            _ => panic!("episode playback must not fetch unselected seasons"),
                        }
                    }
                    "get_ordered_list" if query.contains_key("movie_id") => json!({"total_items":1,"max_page_items":1,"data":[{"id":"8","is_file":true,"cmd":"/media/file_8.mpg"}]}),
                    "get_ordered_list" if query.get("category").is_some_and(|id| id == "5") => json!({"total_items":1,"max_page_items":1,"data":[{"id":"9","name":"Series","is_series":true}]}),
                    "get_ordered_list" if query.get("genre").is_some_and(|id| id == "6") => json!({"total_items":1,"max_page_items":1,"data":[{"id":"10","name":"Channel","archive":1}]}),
                    "get_ordered_list" => json!({"total_items":1,"max_page_items":1,"data":[{"id":"7","name":"Movie","screenshot_uri":"/catalog.png"}]}),
                    "get_movie_details" => json!({"name":"Movie","plot":"Fixture description","cmd":"secret","poster":"/poster.png"}),
                    "get_short_epg" => {
                        assert_eq!(query["ch_id"], "10");
                        if seen.lock().unwrap().iter().filter(|s| *s == "get_short_epg").count() == 3 {
                            json!([{"name":"private invalid response"}])
                        } else {
                            // One invalid slot must not discard the other nine, even on forced refresh.
                            Value::Array((0..10).map(|index| {
                                let start = 1_700_000_000 + index * 1800;
                                let end = if index == 4 { start } else { start + 1800 };
                                json!({"start_timestamp":start.to_string(),"stop_timestamp":end.to_string(),
                                    "name":"Updated guide","duration":"1800"})
                            }).collect())
                        }
                    }
                    "get_simple_data_table" => {
                        assert_eq!(query.get("type").map(String::as_str),Some("epg"));
                        assert_eq!(query.get("ch_id").map(String::as_str),Some("10"));
                        assert!(matches!(query["date"].as_str(), "2023-11-14" | "2023-11-15"));
                        assert!(matches!(query["p"].as_str(), "1" | "2"));
                        json!({"total_items":6,"max_page_items":3,"data":[
                            {"id":"101","ch_id":"10","name":"Archived show","mark_archive":1,"start_timestamp":1700000000,"stop_timestamp":1700001800},
                            {"id":"102","ch_id":"10","name":"Not archived","mark_archive":0,"start_timestamp":1700001800,"stop_timestamp":1700003600},
                            {"id":"103","ch_id":"99","name":"Wrong channel","mark_archive":1,"start_timestamp":1700000000,"stop_timestamp":1700001800}
                        ]})
                    }
                    "create_link" if query.get("type").is_some_and(|kind|kind=="tv_archive") => {
                        assert_eq!(query.get("cmd").map(String::as_str),Some("auto /media/101.mpg"));
                        json!({"cmd":"ffmpeg https://media.invalid/archive?token=fixture"})
                    }
                    "create_link" => json!({"cmd":"ffmpeg https://media.invalid/movie?token=fixture"}),
                    _ => panic!("unexpected fixture operation"),
                };
                Json(json!({"js":js}))
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, fixture_router).await.unwrap();
    });
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(&url), Some(fixture.dir.join("downloads"))).unwrap();
    let router = api::router(app.clone());
    for category in [Value::Null, json!("4")] {
        assert_eq!(
            request(
                &router,
                "POST",
                "/api/v1/catalog/refresh",
                Some(A),
                Some(json!({"kind":"movie","category":category}))
            )
            .await
            .0,
            StatusCode::OK
        );
    }
    {
        // Holding the portal lock (e.g. during sync, EPG, or playback) must not report "Connecting…".
        let _held = app.portals["one"].try_lock().unwrap();
        let (status, summaries) = request(&router, "GET", "/api/v1/portals", Some(A), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(summaries[0]["connected"], true);
        assert_eq!(summaries[0]["busy"], false);
        let (status, conn) = request(
            &router,
            "GET",
            "/api/v1/portals/one/connection",
            Some(A),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(conn, json!({"connected": true, "busy": false}));
    }
    let (status, edited) = request(&router, "PUT", "/api/v1/portals/one", Some(A), Some(json!({
        "label":"Fixture portal","url":url,"mac":"02:00:00:00:00:01","mag520":false,"allow_http_media":true
    }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["connected"], true);
    assert_eq!(edited["allow_http_media"], true);
    assert_eq!(
        request(&router, "GET", "/api/v1/catalog?kind=movie", Some(B), None)
            .await
            .1["items"][0]["title"],
        "Movie"
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/catalog?kind=movie", Some(C), None)
            .await
            .1["items"],
        json!([])
    );
    for hidden in [true, false] {
        assert_eq!(
            request(
                &router,
                "PUT",
                "/api/v1/categories",
                Some(A),
                Some(json!({"kind":"movie","id":"4","hidden":hidden}))
            )
            .await
            .0,
            StatusCode::OK
        );
        let a = request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
            .await
            .1;
        let b = request(&router, "GET", "/api/v1/catalog?kind=movie", Some(B), None)
            .await
            .1;
        assert_eq!(a["items"].as_array().unwrap().is_empty(), hidden);
        assert_eq!(b["items"][0]["artwork"], format!("{url}/catalog.png"));
    }
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/categories",
            Some(C),
            Some(json!({"kind":"movie","id":"4","hidden":true}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let details_request = || {
        request(
            &router,
            "GET",
            "/api/v1/details?kind=movie&id=7",
            Some(A),
            None,
        )
    };
    let ((status, details), duplicate, ()) =
        tokio::join!(details_request(), details_request(), async {
            tokio::time::timeout(std::time::Duration::from_secs(5), stalled.notified())
                .await
                .unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                for path in ["/api/v1/catalog?kind=movie", "/api/v1/search?q=Movie"] {
                    assert_eq!(
                        request(&router, "GET", path, Some(A), None).await.1["items"][0]["id"],
                        "7"
                    );
                }
                for watched in [true, false] {
                    assert_eq!(
                        request(
                            &router,
                            "PUT",
                            "/api/v1/watch",
                            Some(A),
                            Some(json!({"kind":"movie","id":"7","watched":watched}))
                        )
                        .await
                        .0,
                        StatusCode::OK
                    );
                }
            })
            .await
            .expect("cached reads and mutations must not wait for metadata");
            resume.notify_one();
        });
    assert_eq!(duplicate, (status, details.clone()));
    assert_eq!(status, StatusCode::OK);
    assert!(details["details"]
        .as_str()
        .unwrap()
        .contains("Fixture description"));
    assert_eq!(details["artwork"], format!("{url}/poster.png"));
    assert!(!details.to_string().contains("secret"));
    // A second request uses the cached metadata; the provider trace below must stay unchanged.
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/details?kind=movie&id=7",
            Some(A),
            None
        )
        .await
        .1,
        details
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/search?q=Movie", Some(A), None)
            .await
            .1["items"][0]["id"],
        "7"
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/favorites",
            Some(A),
            Some(json!({"kind":"movie","id":"7","value":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
            .await
            .1["items"][0]["favorite"],
        true
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/favorites", Some(B), None)
            .await
            .1,
        json!([])
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/favorites", Some(C), None)
            .await
            .1,
        json!([])
    );
    let (status, session) = request(
        &router,
        "POST",
        "/api/v1/playback",
        Some(A),
        Some(json!({"kind":"movie","id":"7"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(session["url"], "https://media.invalid/movie?token=fixture");
    let path = format!("/api/v1/playback/{}", session["id"].as_i64().unwrap());
    let progress = json!({"position":45,"duration":100,"played":40});
    assert_eq!(
        request(&router, "PUT", &path, Some(B), Some(progress.clone()))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "PUT", &path, Some(C), Some(progress.clone()))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let settings = "/api/v1/portals/one";
    assert_eq!(
        request(&router, "GET", settings, Some(A), None).await.1["allow_multiple_streams"],
        true
    );
    let (status, updated) = request(
        &router,
        "PUT",
        settings,
        Some(A),
        Some(json!({
            "label":"one","url":url,"mac":"02:00:00:00:00:01","allow_multiple_streams":false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["allow_multiple_streams"], false);
    for token in [A, B] {
        let (status, response) = request(
            &router,
            "POST",
            "/api/v1/playback",
            Some(token),
            Some(json!({"kind":"movie","id":"7"})),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response["error"]["code"], "playback_active");
    }
    assert_eq!(
        request(&router, "GET", &path, Some(B), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "GET", &path, Some(A), None).await.1["id"],
        session["id"]
    );
    assert_eq!(
        request(&router, "PUT", &path, Some(A), Some(progress))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "DELETE", &path, Some(A), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "DELETE", &path, Some(A), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/watch?kind=movie&id=7",
            Some(A),
            None
        )
        .await
        .1["position"],
        45
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/watch?kind=movie&id=7",
            Some(B),
            None
        )
        .await
        .1["position"],
        0
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/history", Some(A), None)
            .await
            .1[0]["item"]["id"],
        "7"
    );
    let (status, resumed) = request(
        &router,
        "POST",
        "/api/v1/playback",
        Some(A),
        Some(json!({"kind":"movie","id":"7"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resumed["resume"], 45);
    let path = format!("/api/v1/playback/{}", resumed["id"].as_i64().unwrap());
    assert_eq!(
        request(&router, "DELETE", &path, Some(A), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        *trace.lock().unwrap(),
        [
            "handshake",
            "get_profile",
            "get_categories",
            "get_ordered_list",
            "handshake",
            "get_profile",
            "get_movie_details",
            "get_ordered_list",
            "create_link",
            "handshake",
            "get_profile",
            "get_ordered_list",
            "create_link"
        ]
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/catalog/sync",
            Some(A),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let live = request(&router, "GET", "/api/v1/catalog?kind=live", Some(A), None)
                .await
                .1;
            let series = request(&router, "GET", "/api/v1/catalog?kind=series", Some(A), None)
                .await
                .1;
            if live["items"][0]["id"] == "10" && series["items"][0]["id"] == "9" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("background refresh published the TV and series catalog");
    let portal = app.portals["one"].clone();
    drop(
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            portal.catalog_sync.acquire(),
        )
        .await
        .unwrap()
        .unwrap(),
    );
    let count = trace.lock().unwrap().len();
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/catalog/sync",
            Some(A),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    drop(
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            portal.catalog_sync.acquire(),
        )
        .await
        .unwrap()
        .unwrap(),
    );
    assert_eq!(
        trace.lock().unwrap().len(),
        count,
        "warm catalog sync must not contact the provider"
    );
    // The catalog contains the title but its episode hierarchy has not been fetched.
    let series = "/api/v1/series?id=9";
    assert_eq!(
        request(&router, "GET", series, Some(C), None).await.0,
        StatusCode::NOT_FOUND
    );
    let (a, b) = tokio::join!(
        request(&router, "GET", series, Some(A), None),
        request(&router, "GET", series, Some(B), None)
    );
    for (status, data) in [a, b] {
        assert_eq!(status, StatusCode::OK);
        assert_eq!(data["complete"], true);
        assert_eq!(data["episodes"][0]["season"], "91");
        assert_eq!(data["episodes"][0]["id"], "92");
    }
    assert_eq!(
        trace.lock().unwrap().len(),
        count + 2,
        "concurrent cold opens share one hierarchy fetch"
    );
    assert_eq!(
        request(&router, "GET", series, Some(A), None).await.1["episodes"][0]["id"],
        "92"
    );
    assert_eq!(
        trace.lock().unwrap().len(),
        count + 2,
        "cached series must not contact the provider"
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/series",
            Some(A),
            Some(json!({"id":"9"}))
        )
        .await
        .1["count"],
        1
    );
    assert_eq!(
        trace.lock().unwrap().len(),
        count + 4,
        "manual refresh still contacts the provider"
    );
    let cold = trace.lock().unwrap().len();
    let grant = app
        .bind_catalog(app.authenticate(A).unwrap())
        .await
        .ok()
        .expect("bind provider scope");
    let resolve =
        || crate::media::playback_episode(&app, &grant, "90".into(), "902".into(), "922".into());
    let (first, second) = tokio::join!(resolve(), resolve());
    for result in [first, second] {
        let (episode, title) = result.ok().expect("episode metadata must resolve");
        assert_eq!(episode.number.as_deref(), Some("2"));
        assert_eq!(title, "Episode two");
    }
    assert_eq!(
        trace.lock().unwrap().len(),
        cold + 4,
        "both starts share the four selected metadata pages"
    );
    assert!(resolve().await.is_ok());
    assert_eq!(
        trace.lock().unwrap().len(),
        cold + 4,
        "warm playback metadata stays local"
    );
    let before = trace.lock().unwrap().len();
    let (status, movies) = request(
        &router,
        "GET",
        "/api/v1/favorites?kind=movie&sort=name_desc",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(movies[0]["id"], "7");
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/favorites?kind=series&sort=updated",
            Some(B),
            None
        )
        .await
        .1,
        json!([])
    );
    assert_eq!(
        trace.lock().unwrap().len(),
        before,
        "favorite reads do not access the provider"
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/catalog?kind=movie&sort=updated&pin_favorites=false",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/catalog?kind=movie&sort=bad",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/favorites?sort=bad", Some(A), None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    for sort in ["channel_number", "channel_number_desc"] {
        assert_eq!(
            request(
                &router,
                "GET",
                &format!("/api/v1/catalog?kind=live&sort={sort}"),
                Some(A),
                None
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            request(
                &router,
                "GET",
                &format!("/api/v1/favorites?kind=live&sort={sort}"),
                Some(A),
                None
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            request(
                &router,
                "GET",
                &format!("/api/v1/catalog?kind=movie&sort={sort}"),
                Some(A),
                None
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/catalog?kind=live&sort=updated",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/catalog?kind=live&sort=updated_asc",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    for sort in ["updated", "updated_asc"] {
        let (status, favs) = request(
            &router,
            "GET",
            &format!("/api/v1/favorites?kind=movie&sort={sort}"),
            Some(A),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(favs[0]["updated"].as_i64().is_some());
        assert_eq!(
            request(
                &router,
                "GET",
                &format!("/api/v1/favorites?kind=live&sort={sort}"),
                Some(A),
                None
            )
            .await
            .0,
            StatusCode::OK
        );
    }
    let account = app.portals["one"].key.clone();
    app.store
        .run(move |db| db.replace_guide(&account, "10", 1, &[]))
        .await
        .unwrap();
    for force in [false, true] {
        let held = app.portals["one"].try_lock().unwrap();
        let path = format!("/api/v1/epg?id=10&force={force}");
        let read = request(&router, "GET", &path, Some(A), None);
        tokio::pin!(read);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), &mut read)
                .await
                .is_err()
        );
        drop(held);
        let (status, guide) = read.await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(guide["refresh_failed"], false);
        assert_eq!(guide["programs"][0]["title"], "Updated guide");
        assert_eq!(guide["programs"].as_array().unwrap().len(), 9);
        assert_eq!(guide["programs"][4]["start"], 1_700_009_000);
    }
    assert_eq!(
        request(&router, "GET", "/api/v1/epg?id=10", Some(A), None)
            .await
            .1["refresh_failed"],
        false
    );
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .iter()
            .filter(|s| *s == "get_short_epg")
            .count(),
        2
    );
    let retry = "/api/v1/epg?id=10&force=true";
    let failed = request(&router, "GET", retry, Some(A), None).await.1;
    assert_eq!(failed["refresh_failed"], true);
    assert_eq!(
        failed["refresh_message"],
        "The IPTV portal returned an invalid response."
    );
    assert_eq!(failed["programs"][0]["title"], "Updated guide");
    assert_eq!(failed["programs"].as_array().unwrap().len(), 9);
    assert_eq!(
        request(&router, "GET", retry, Some(A), None).await.1["refresh_failed"],
        false
    );
    let archive = "/api/v1/catchup?id=10&date=2023-11-14";
    assert_eq!(
        request(&router, "GET", archive, Some(C), None).await.0,
        StatusCode::NOT_FOUND
    );
    let get_guide = || request(&router, "GET", archive, Some(A), None);
    let ((status, programs), other) = tokio::join!(get_guide(), get_guide());
    assert_eq!(other, (status, programs.clone()));
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .iter()
            .filter(|s| *s == "get_simple_data_table")
            .count(),
        2
    );
    assert_eq!(status, StatusCode::OK);
    assert_eq!(programs["items"].as_array().unwrap().len(), 1);
    assert_eq!(programs["items"][0]["id"], "101");
    assert!(!programs.to_string().contains("cmd"));
    let valid = json!({"kind":"catchup","id":"10","date":"2023-11-14","program":"101"});
    let invalid = json!({"kind":"catchup","id":"10","date":"2023-11-14","program":"102"});
    let transfers = "/api/v1/transfers";
    assert_eq!(
        request(&router, "POST", transfers, Some(A), Some(invalid.clone()))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "POST", transfers, Some(C), Some(valid.clone()))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "POST", "/api/v1/playback", Some(A), Some(invalid))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, lease) = request(
        &router,
        "POST",
        "/api/v1/playback",
        Some(A),
        Some(valid.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lease["url"], "https://media.invalid/archive?token=fixture");
    let (status, queued) = request(&router, "POST", transfers, Some(A), Some(valid.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        request(&router, "POST", transfers, Some(A), Some(valid))
            .await
            .1,
        queued
    );
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .iter()
            .filter(|action| *action == "get_simple_data_table")
            .count(),
        2,
        "playback and download selections must reuse the fresh guide"
    );
    let (_, jobs) = request(&router, "GET", transfers, Some(A), None).await;
    assert_eq!(
        jobs["items"],
        json!([{
            "id":queued["id"],"title":"Archived show","kind":"catchup","state":"queued","bytes":0,"error":null,
            "archive":{"channel":"10","channel_title":"Channel","start":1700000000}
        }])
    );
    let transfer = format!("{transfers}/{}", queued["id"]);
    assert_eq!(
        request(
            &router,
            "PUT",
            &transfer,
            Some(A),
            Some(json!({"action":"stop"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "DELETE", &transfer, Some(A), None).await.0,
        StatusCode::OK
    );
    let path = format!("/api/v1/playback/{}", lease["id"].as_i64().unwrap());
    assert_eq!(
        request(&router, "DELETE", &path, Some(A), None).await.0,
        StatusCode::OK
    );

    let cold = json!({"kind":"catchup","id":"10","date":"2023-11-15","program":"101"});
    let (status, lease) = request(&router, "POST", "/api/v1/playback", Some(A), Some(cold)).await;
    assert_eq!(status, StatusCode::OK);
    let path = format!("/api/v1/playback/{}", lease["id"].as_i64().unwrap());
    assert_eq!(
        request(&router, "DELETE", &path, Some(A), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .iter()
            .filter(|action| *action == "get_simple_data_table")
            .count(),
        4,
        "cold playback populates one two-page guide"
    );
    let (_, guide) = request(
        &router,
        "GET",
        "/api/v1/catchup?id=10&date=2023-11-15",
        Some(A),
        None,
    )
    .await;
    assert_eq!(guide["items"][0]["id"], "101");
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .iter()
            .filter(|action| *action == "get_simple_data_table")
            .count(),
        4,
        "the guide view reuses the snapshot populated by playback"
    );

    // Exercise the same connection with single-stream restrictions still enabled.
    let portal = &app.portals["one"];
    let background = async {
        for _ in 0..12 {
            let _guard = portal.background_lock().await;
            let (reply, result) = tokio::sync::oneshot::channel();
            portal
                .commands
                .send(media_hub_core::Command::CategoryStep {
                    account: portal.key.clone(),
                    kind: media_hub_providers::stalker::Kind::Movie,
                    id: "4".into(),
                    refresh_live: false,
                    pages: Box::default(),
                    reply,
                })
                .unwrap();
            assert!(matches!(result.await, Ok(Ok(Ok(items))) if !items.is_empty()));
        }
    };
    let browse = async {
        for _ in 0..50 {
            for path in ["/api/v1/catalog?kind=movie", "/api/v1/search?q=Movie"] {
                let (status, page) = request(&router, "GET", path, Some(B), None).await;
                assert_eq!(status, StatusCode::OK);
                assert!(!page["items"].as_array().unwrap().is_empty());
            }
        }
    };
    let switching = async {
        for _ in 0..6 {
            let (status, lease) = request(
                &router,
                "POST",
                "/api/v1/playback",
                Some(A),
                Some(json!({"kind":"movie","id":"7"})),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            let path = format!("/api/v1/playback/{}", lease["id"].as_i64().unwrap());
            assert_eq!(
                request(&router, "DELETE", &path, Some(A), None).await.0,
                StatusCode::OK
            );
            assert_eq!(
                request(&router, "GET", &path, Some(A), None).await.0,
                StatusCode::NOT_FOUND
            );
        }
    };
    tokio::join!(background, browse, switching);
    app.stop().await;
    server.abort();
}

#[tokio::test]
async fn websocket_filters_account_and_profile_and_reconnects() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
        time::{timeout, Duration},
    };
    async fn open(addr: std::net::SocketAddr, token: &str, origin: bool) -> (TcpStream, String) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let origin_header = if origin {
            "Origin: https://untrusted.invalid\r\n"
        } else {
            ""
        };
        let req=format!("GET /api/v1/events HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{origin_header}\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") {
            header.push(
                timeout(Duration::from_secs(5), stream.read_u8())
                    .await
                    .unwrap()
                    .unwrap(),
            );
            assert!(header.len() < 8192);
        }
        (stream, String::from_utf8(header).unwrap())
    }
    async fn event(stream: &mut TcpStream) -> Value {
        timeout(Duration::from_secs(5), async {
            let op = stream.read_u8().await.unwrap();
            assert_eq!(op, 0x81);
            let len = stream.read_u8().await.unwrap();
            assert_eq!(len & 0x80, 0);
            let len = if len == 126 {
                stream.read_u16().await.unwrap() as usize
            } else {
                len as usize
            };
            assert!(len < 4096);
            let mut bytes = vec![0; len];
            stream.read_exact(&mut bytes).await.unwrap();
            serde_json::from_slice(&bytes).unwrap()
        })
        .await
        .unwrap()
    }
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = api::router(app.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    assert!(open(addr, A, true).await.1.starts_with("HTTP/1.1 403"));
    assert!(open(addr, "invalid", false)
        .await
        .1
        .starts_with("HTTP/1.1 401"));
    let (mut a, head) = open(addr, A, false).await;
    assert!(head.starts_with("HTTP/1.1 101"));
    let (mut b, head) = open(addr, B, false).await;
    assert!(head.starts_with("HTTP/1.1 101"));
    let profile = app.authenticate(A).unwrap().profile;
    app.events.publish("two".into(), None, "other_account");
    app.events.publish("one".into(), Some(profile), "watch");
    app.events.publish("one".into(), None, "catalog");
    assert_eq!(event(&mut a).await["topic"], "watch");
    assert_eq!(event(&mut a).await["topic"], "catalog");
    assert_eq!(event(&mut b).await["topic"], "catalog");
    drop(a);
    let (mut a, head) = open(addr, A, false).await;
    assert!(head.starts_with("HTTP/1.1 101"));
    app.events
        .publish_item("one".into(), profile, "watch", "series", "s1".into());
    let scoped = event(&mut a).await;
    assert_eq!(scoped["topic"], "watch");
    assert_eq!(scoped["item"], json!({"kind":"series","id":"s1"}));
    app.events.publish_item(
        "one".into(),
        profile,
        "favorites",
        "live",
        "private-channel".into(),
    );
    let live = event(&mut a).await;
    assert_eq!(live["topic"], "favorites");
    assert!(live.get("item").is_none());
    app.stop().await;
    server.abort();
}

#[tokio::test]
async fn youtube_endpoints_require_a_server_grant_and_have_no_callback() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let router = api::router(app.clone());
    for endpoint in [
        "status",
        "subscriptions",
        "videos",
        "queue",
        "playlists",
        "playlist-items?playlist=LL",
    ] {
        let path = format!("/api/v1/youtube/{endpoint}");
        assert_eq!(
            request(&router, "GET", &path, None, None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/youtube/playlist-favorite",
            None,
            Some(json!({"id":"LL","value":true}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/youtube/watched",
            None,
            Some(json!({"id":"abcdefghijk","value":true}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let status = request(&router, "GET", "/api/v1/youtube/status", Some(A), None)
        .await
        .1;
    assert_eq!(status["configured"], false);
    assert_eq!(status["connected"], false);
    app.stop().await;
}

#[tokio::test]
async fn saved_media_is_account_scoped_ranged_and_revocable() {
    use media_hub_library::TransferTarget;
    let fixture = Fixture::new();
    let root = fixture.dir.join("downloads");
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), Some(root.clone())).unwrap();
    let key = app.portals["one"].key.clone();
    let id = app
        .store
        .run(move |db| {
            let id = db
                .enqueue_transfer(&key, &TransferTarget::Movie("7".into()), "Saved movie")?
                .unwrap();
            assert_eq!(db.claim_transfer(&key, false)?.unwrap().id, id);
            db.finish_transfer(&key, id, 10, None, false, || Ok(()))?;
            Ok::<_, rusqlite::Error>(id)
        })
        .await
        .unwrap();
    let file = root.join(format!("{id}.mkv"));
    fs::write(&file, b"0123456789").unwrap();
    let router = api::router(app.clone());
    assert_eq!(
        request(&router, "GET", "/api/v1/transfers", None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/transfers", Some(A), None)
            .await
            .1["items"][0]["id"],
        id
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/transfers", Some(C), None)
            .await
            .1["items"],
        json!([])
    );
    let payload = json!({"kind":"saved","id":id.to_string()});
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/playback",
            Some(C),
            Some(payload.clone())
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let stalled = app.portals["one"].try_lock().unwrap();
    let (status, lease) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request(&router, "POST", "/api/v1/playback", Some(A), Some(payload)),
    )
    .await
    .expect("saved playback must not acquire the portal");
    drop(stalled);
    assert_eq!(status, StatusCode::OK);
    let url = lease["url"].as_str().unwrap();
    let session = format!("/api/v1/playback/{}", lease["id"].as_i64().unwrap());
    let transfer = format!("/api/v1/transfers/{id}");
    assert_eq!(request(&router,"PUT","/api/v1/portals/one",Some(A),Some(json!({
        "label":"one","url":"http://127.0.0.1:9","mac":"02:00:00:00:00:01","allow_multiple_streams":false
    }))).await.0,StatusCode::OK);
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(url)
                .header("range", "bytes=2-5")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["content-range"], "bytes 2-5/10");
    assert_eq!(
        &to_bytes(response.into_body(), 100).await.unwrap()[..],
        b"2345"
    );
    let wrong = format!("/api/v1/saved/stream/a/{}", "0".repeat(64));
    assert_eq!(
        request(&router, "GET", &wrong, None, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "DELETE", &transfer, Some(A), None).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        request(&router, "DELETE", &session, Some(A), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", url, None, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&router, "DELETE", &transfer, Some(A), None).await.0,
        StatusCode::OK
    );
    assert!(!file.exists());
    app.stop().await;
}

#[tokio::test]
async fn completed_catalog_status_count_uses_the_locked_viewer_snapshot() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let portal = &app.portals["one"];
    let account = portal.key.clone();
    let (scope, generation) = portal.remote_scope();
    let scan_scope = scope.clone();
    app.store
        .run(move |db| {
            db.category(&account, "live", "news", "News")?;
            let rows = [
                Item {
                    id: "visible".into(),
                    kind: "live".into(),
                    parent: None,
                    title: "Visible".into(),
                    raw: "{}".into(),
                    added: None,
                },
                Item {
                    id: "restricted".into(),
                    kind: "live".into(),
                    parent: None,
                    title: "Restricted".into(),
                    raw: json!({"censored":true}).to_string(),
                    added: None,
                },
            ];
            db.merge_category(&account, "live", "news", &rows, true)?;
            db.save_catalog_scan_page(
                &account,
                &scan_scope,
                "live",
                "news",
                r#"{"count":9,"total":99}"#,
                &[],
            )?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    portal
        .catalog_jobs
        .record(&(scope, generation, "live", Some("news".into())), &Ok(999));
    let response = request(
        &api::router(app.clone()),
        "GET",
        "/api/v1/catalog/status?kind=live&category=news",
        Some(A),
        None,
    )
    .await
    .1;
    assert_eq!(response["state"], "completed");
    assert_eq!(response["count"], 1);
    assert_eq!(response["available"], 1);
    assert!(response["observed_rows"].is_null());
    assert!(response["reported_rows"].is_null());
    assert!(response["last_progress"].is_number());
    app.stop().await;
}

#[tokio::test]
async fn token_sets_persistent_password_and_reset_revokes_only_its_client() {
    let fixture = Fixture::new();
    let url = "http://127.0.0.1:9";
    let app = App::new_for_test(fixture.config(url), None).unwrap();
    let router = api::router(app.clone());
    let path = "/api/v1/password";
    let old = "original-password";
    let new = "replacement-password";
    let other = "independent-password";
    assert_eq!(
        request(&router, "GET", path, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            None,
            Some(json!({"password":old,"token":A}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&router, "GET", path, Some(A), None).await.1,
        json!({"configured":false,"can_reset":true})
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(A),
            Some(json!({"password":"short","token":A}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(A),
            Some(json!({"password":old,"token":B}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/login",
            None,
            Some(json!({"client":"a","password":old}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(A),
            Some(json!({"password":old,"token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", path, Some(B), None).await.1["configured"],
        false
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(B),
            Some(json!({"password":other,"token":B}))
        )
        .await
        .0,
        StatusCode::OK
    );
    // Login works without specifying client ID when password matches a unique client.
    let (status, body) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"password":old})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let first = body["token"].as_str().unwrap().to_owned();
    assert_eq!(first.len(), 64);
    assert_ne!(first, A);
    let (status, body) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"client":"a","password":old})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let second = body["token"].as_str().unwrap().to_owned();
    assert_ne!(first, second);
    let (status, body) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"client":"b","password":other})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let independent = body["token"].as_str().unwrap().to_owned();
    assert_eq!(
        request(&router, "GET", path, Some(&first), None).await.1,
        json!({"configured":true,"can_reset":true})
    );
    // Password-authenticated sessions cannot reset using their session token or another client's token.
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(&first),
            Some(json!({"password":new,"token":&first}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(&first),
            Some(json!({"password":new,"token":B}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let binding = app.password_binding("a").unwrap();
    let hash = app
        .store
        .run(move |db| db.client_password("a", &binding))
        .await
        .unwrap()
        .unwrap();
    assert!(hash.starts_with("pbkdf2-sha256$600000$"));
    assert!(!hash.contains(old));
    // Password-authenticated session CAN reset when the client's provisioned token is supplied.
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(&first),
            Some(json!({"password":new,"token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    for token in [&first, &second] {
        assert_eq!(
            request(&router, "GET", "/api/v1/portals", Some(token), None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    for token in [A, independent.as_str()] {
        assert_eq!(
            request(&router, "GET", "/api/v1/portals", Some(token), None)
                .await
                .0,
            StatusCode::OK
        );
    }
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/login",
            None,
            Some(json!({"client":"a","password":old}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"password":new})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let persistent = body["token"].as_str().unwrap().to_owned();
    app.stop().await;
    drop(router);
    drop(app);

    for id in ["one", "two"] {
        fs::remove_file(fixture.dir.join(format!("{id}.json"))).unwrap();
    }
    let app = App::new_for_test(fixture.config(url), None).unwrap();
    let router = api::router(app.clone());
    assert_eq!(
        request(&router, "GET", path, Some(A), None).await.1["configured"],
        true
    );
    for token in [&persistent, &independent] {
        assert_eq!(
            request(&router, "GET", "/api/v1/portals", Some(token), None)
                .await
                .0,
            StatusCode::OK
        );
    }
    for token in [&first, &second] {
        assert_eq!(
            request(&router, "GET", "/api/v1/portals", Some(token), None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        request(&router, "DELETE", "/api/v1/login", Some(&independent), None)
            .await
            .1["revoked"],
        true
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/portals", Some(&independent), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    app.stop().await;
    drop(router);
    drop(app);

    for id in ["one", "two"] {
        fs::remove_file(fixture.dir.join(format!("{id}.json"))).unwrap();
    }
    let mut config = fixture.config(url);
    let rotated = "d".repeat(64);
    config.clients[0].token = rotated.clone();
    let app = App::new_for_test(config, None).unwrap();
    let router = api::router(app.clone());
    assert_eq!(
        request(&router, "GET", path, Some(&rotated), None).await.1["configured"],
        false
    );
    // Sign-out remains in effect after restart and a changed grant invalidates its sessions.
    for token in [&independent, &persistent] {
        assert_eq!(
            request(&router, "GET", "/api/v1/portals", Some(token), None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/login",
            None,
            Some(json!({"client":"a","password":new}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            path,
            Some(&rotated),
            Some(json!({"password":new,"token":&rotated}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/login",
            None,
            Some(json!({"client":"a","password":new}))
        )
        .await
        .0,
        StatusCode::OK
    );
    app.stop().await;
}

#[tokio::test]
async fn parental_pin_is_global_but_unlock_is_profile_and_client_scoped() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let key = app.portals["one"].key.clone();
    app.store
        .run(move |db| {
            db.category(&key, "live", "adult", "Adult 18+")?;
            db.category(&key, "live", "news", "News")?;
            db.merge_category(
                &key,
                "live",
                "adult",
                &[Item {
                    id: "restricted".into(),
                    kind: "live".into(),
                    parent: None,
                    title: "Restricted channel".into(),
                    raw: "{}".into(),
                    added: None,
                }],
                true,
            )?;
            db.merge_category(
                &key,
                "live",
                "news",
                &[Item {
                    id: "normal".into(),
                    kind: "live".into(),
                    parent: None,
                    title: "News channel".into(),
                    raw: "{}".into(),
                    added: None,
                }],
                true,
            )
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    let parental = "/api/v1/parental";
    let unlock = "/api/v1/parental/unlock";
    let catalog = "/api/v1/catalog?kind=live";
    assert_eq!(
        request(&router, "GET", catalog, Some(A), None).await.1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/details?kind=live&id=restricted",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/playback",
            Some(A),
            Some(json!({"kind":"live","id":"restricted"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            parental,
            Some(A),
            Some(json!({"pin":"1234","token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", parental, Some(C), None).await.1["configured"],
        true
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/password",
            Some(A),
            Some(json!({"password":"parental-test-password","token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, password_session) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"client":"a","password":"parental-test-password"})),
    )
    .await;
    let password_session = password_session["token"].as_str().unwrap();
    assert_eq!(
        request(&router, "GET", parental, Some(password_session), None)
            .await
            .1["can_reset"],
        true
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            parental,
            Some(password_session),
            Some(json!({"pin":"5678","token":password_session}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "PUT",
            parental,
            Some(password_session),
            Some(json!({"pin":"5678","token":B}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &router,
            "POST",
            unlock,
            Some(A),
            Some(json!({"pin":"9999"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = request(
        &router,
        "POST",
        unlock,
        Some(A),
        Some(json!({"pin":"1234"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = body["session"].as_str().unwrap();
    let rows = adult_request(&router, "GET", catalog, Some(A), None, Some(session), None)
        .await
        .1;
    assert_eq!(rows["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        adult_request(&router, "GET", catalog, Some(B), None, Some(session), None)
            .await
            .1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, child) = request(
        &router,
        "POST",
        "/api/v1/profiles",
        Some(A),
        Some(json!({"name":"Guest"})),
    )
    .await;
    assert_eq!(
        adult_request(
            &router,
            "GET",
            catalog,
            Some(A),
            child["id"].as_i64(),
            Some(session),
            None
        )
        .await
        .1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        adult_request(
            &router,
            "DELETE",
            unlock,
            Some(A),
            None,
            Some(session),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        adult_request(&router, "GET", catalog, Some(A), None, Some(session), None)
            .await
            .1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (_, body) = request(
        &router,
        "POST",
        unlock,
        Some(A),
        Some(json!({"pin":"1234"})),
    )
    .await;
    assert_eq!(
        request(
            &router,
            "PUT",
            parental,
            Some(password_session),
            Some(json!({"pin":"4321","token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        adult_request(
            &router,
            "GET",
            catalog,
            Some(A),
            None,
            body["session"].as_str(),
            None
        )
        .await
        .1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    drop(router);
}

#[tokio::test]
async fn portals_can_be_added_edited_switched_and_persisted_without_exposing_secrets() {
    let fixture = Fixture::new();
    let cfg = fixture.config("http://127.0.0.1:9");
    let app = App::new_for_test(cfg.clone(), None).unwrap();
    let key = app.portals["one"].key.clone();
    let router = api::router(app.clone());

    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/password",
            Some(A),
            Some(json!({"password":"portal-admin-password","token":A}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, pw) = request(
        &router,
        "POST",
        "/api/v1/login",
        None,
        Some(json!({"client":"a","password":"portal-admin-password"})),
    )
    .await;
    let pw_token = pw["token"].as_str().unwrap();

    // Password-authenticated sessions cannot inspect secrets metadata, add, or edit portals.
    let (status, list) = request(&router, "GET", "/api/v1/portals", Some(pw_token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list[0]["can_manage"], false);
    assert_eq!(
        request(&router, "GET", "/api/v1/portals/one", Some(pw_token), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(request(&router, "POST", "/api/v1/portals", Some(pw_token), Some(json!({
        "label":"Second","url":"https://second.example/stalker_portal","mac":"02:00:00:00:00:10"
    }))).await.0, StatusCode::FORBIDDEN);

    // Cross-account isolation remains enforced.
    assert_eq!(
        request(&router, "GET", "/api/v1/portals/two", Some(A), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // Add a MAG520 portal via recovery token and validate required fields.
    assert_eq!(request(&router, "POST", "/api/v1/portals", Some(A), Some(json!({
        "label":"Bad MAG","url":"https://mag.example","mac":"02:00:00:00:00:22","mag520":true
    }))).await.0, StatusCode::BAD_REQUEST);
    let (status, created) = request(&router, "POST", "/api/v1/portals", Some(A), Some(json!({
        "label":"Backup MAG","url":"https://mag.example","mac":"02:00:00:00:00:22","mag520":true,
        "allow_http_media":true,
        "serial":"SERIALNUMBER1","device_id":"a".repeat(64),"device_id2":"SECRET_ID2",
        "signature":"SECRET_SIG","prehash":"b".repeat(40),"hw_version_2":"HW2","adid":"SECRET_ADID",
        "timezone":"UTC","user_agent":"CustomAgent/1.0"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["allow_http_media"], false);
    let created_id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["active"], false);
    assert_eq!(created["connected"], false);

    // Inspect never exposes raw secret strings.
    let (status, inspected) = request(
        &router,
        "GET",
        &format!("/api/v1/portals/{created_id}"),
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let serialized = inspected.to_string();
    for secret in ["SERIALNUMBER1", "SECRET_ID2", "SECRET_SIG", "SECRET_ADID"] {
        assert!(!serialized.contains(secret));
    }
    assert_eq!(inspected["configured"]["serial"], true);
    assert_eq!(inspected["configured"]["signature"], true);

    // Reject duplicate identity (URL + MAC).
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/portals",
            Some(A),
            Some(json!({
                "label":"Duplicate","url":"https://mag.example","mac":"02:00:00:00:00:22"
            }))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // Edit portal omitting secrets keeps stored secrets intact and updates URL/label/overrides.
    let (status, updated) = request(&router, "PUT", &format!("/api/v1/portals/{created_id}"), Some(A), Some(json!({
        "label":"Backup MAG Renamed","url":"https://mag2.example","mac":"02:00:00:00:00:22","mag520":true,
        "timezone":"America/New_York"
    }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["label"], "Backup MAG Renamed");
    assert_eq!(updated["url"], "https://mag2.example");

    // Edit primary portal URL/label/allow_http_media and disconnect active session.
    let (status, edited_primary) = request(&router, "PUT", "/api/v1/portals/one", Some(A), Some(json!({
        "label":"Primary Updated","url":"http://127.0.0.1:99","mac":"02:00:00:00:00:01","mag520":false,"allow_http_media":true
    }))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited_primary["label"], "Primary Updated");
    assert_eq!(edited_primary["allow_http_media"], true);
    assert_eq!(
        request(
            &router,
            "DELETE",
            "/api/v1/portals/one/connection",
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::OK
    );

    drop(router);
    app.stop().await;

    // Reload from disk and verify portals, preserved account_key (client password), and 0600 file permissions.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let managed = fixture.dir.join("one.json.managed.json");
        assert_eq!(
            fs::metadata(&managed).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let reloaded = App::new_for_test(cfg, None).unwrap();
    assert_eq!(reloaded.portals["one"].key, key);
    let reloaded_router = api::router(reloaded.clone());
    let (status, list) = request(&reloaded_router, "GET", "/api/v1/portals", Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|p| p["id"] == "one"
        && p["label"] == "Primary Updated"
        && p["url"] == "http://127.0.0.1:99"
        && p["allow_http_media"] == true));
    assert!(items.iter().any(|p| p["id"] == created_id
        && p["label"] == "Backup MAG Renamed"
        && p["url"] == "https://mag2.example"));
    assert_eq!(
        request(
            &reloaded_router,
            "POST",
            "/api/v1/login",
            None,
            Some(json!({"client":"a","password":"portal-admin-password"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    drop(reloaded_router);
    reloaded.stop().await;
}

#[tokio::test]
async fn silent_portal_times_out_without_blocking_local_state() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fixture = Fixture::new();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut config = fixture.config(&url);
    // Enable the browser entry point with a minimal fixture UI.
    fs::write(fixture.dir.join("index.html"), "<html></html>").unwrap();
    config.web_ui = Some(fixture.dir.clone());
    let downloads = fixture.dir.join("downloads");
    let app = App::new_for_test(config, Some(downloads.clone())).unwrap();
    let account = app.portals["one"].key.clone();
    let saved_id = app
        .store
        .run(move |db| {
            db.category(&account, "movie", "films", "Films")?;
            db.merge_category(
                &account,
                "movie",
                "films",
                &[Item {
                    id: "42".into(),
                    kind: "movie".into(),
                    parent: None,
                    title: "Cached".into(),
                    raw: "{}".into(),
                    added: None,
                }],
                true,
            )?;
            db.category(&account, "series", "shows", "Shows")?;
            db.merge_category(
                &account,
                "series",
                "shows",
                &[Item {
                    id: "series-7".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Cached show".into(),
                    raw: "{}".into(),
                    added: None,
                }],
                true,
            )?;
            let node = |id: &str, title: &str, number| media_hub_library::SeriesNode {
                id: id.into(),
                title: title.into(),
                number,
            };
            db.cache_series_nodes(
                &account,
                "series-7",
                None,
                &[
                    node("s1", "Season One", None),
                    node("s2", "Season Two", None),
                ],
            )?;
            let mut records = Vec::new();
            for (order, season) in ["s1", "s2"].into_iter().enumerate() {
                db.cache_series_nodes(
                    &account,
                    "series-7",
                    Some(season),
                    &[node("e1", "Pilot", Some("1".into()))],
                )?;
                records.push(media_hub_library::EpisodeRecord {
                    season: season.into(),
                    id: "e1".into(),
                    watch_id: json!(["series-7", season, "e1"]).to_string(),
                    title: "Pilot".into(),
                    season_order: order as i64,
                    episode_order: 0,
                });
            }
            db.merge_series(&account, "series-7", &records, true)?;
            let id = db
                .enqueue_transfer(
                    &account,
                    &media_hub_library::TransferTarget::Movie("42".into()),
                    "Cached",
                )?
                .unwrap();
            assert_eq!(db.claim_transfer(&account, false)?.unwrap().id, id);
            db.finish_transfer(&account, id, 10, None, false, || Ok(()))?;
            Ok::<_, rusqlite::Error>(id)
        })
        .await
        .unwrap();
    fs::write(downloads.join(format!("{saved_id}.mkv")), b"0123456789").unwrap();
    let router = api::router(app.clone());
    let client = router.clone();
    let pending = tokio::spawn(async move {
        request(
            &client,
            "GET",
            "/api/v1/details?kind=movie&id=42",
            Some(A),
            None,
        )
        .await
    });
    // Accept the TCP connection and never send HTTP headers.
    let (_socket, _) = tokio::time::timeout(std::time::Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        for (path, body) in [
            (
                "/api/v1/favorites",
                json!({"kind":"movie","id":"42","value":true}),
            ),
            (
                "/api/v1/watch",
                json!({"kind":"movie","id":"42","watched":true}),
            ),
        ] {
            assert_eq!(
                request(&router, "PUT", path, Some(A), Some(body)).await.0,
                StatusCode::OK
            );
        }
        for path in ["/api/v1/catalog?kind=movie", "/api/v1/search?q=Cached"] {
            let item = &request(&router, "GET", path, Some(A), None).await.1["items"][0];
            assert_eq!(item["id"], "42");
            assert_eq!(item["favorite"], true);
            assert_eq!(item["watched"], true);
        }
        let transfer = "/api/v1/transfers";
        let single = json!({"kind":"series","id":"series-7","season":"s1","episode":"e1"});
        let (status, episode) =
            request(&router, "POST", transfer, Some(A), Some(single.clone())).await;
        assert_eq!(status, StatusCode::OK);
        assert!(episode["id"].is_number());
        assert_eq!(
            request(&router, "POST", transfer, Some(A), Some(single))
                .await
                .1,
            episode
        );
        let all = json!({"kind":"series","id":"series-7"});
        assert_eq!(
            request(&router, "POST", transfer, Some(A), Some(all.clone())).await,
            (StatusCode::OK, json!({"added":1}))
        );
        assert_eq!(
            request(&router, "POST", transfer, Some(A), Some(all)).await,
            (StatusCode::OK, json!({"added":0}))
        );
        let missing = json!({"kind":"series","id":"series-7","season":"missing"});
        assert_eq!(
            request(&router, "POST", transfer, Some(A), Some(missing))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        for route in ["/api/v1/playback", "/api/v1/browser/playback"] {
            let (status, lease) = request(
                &router,
                "POST",
                route,
                Some(A),
                Some(json!({"kind":"saved","id":saved_id.to_string()})),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{route}");
            let url = lease["url"].as_str().unwrap();
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(url)
                        .header("range", "bytes=2-5")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(
                &to_bytes(response.into_body(), 10).await.unwrap()[..],
                b"2345"
            );
            let session = format!("/api/v1/playback/{}", lease["id"].as_i64().unwrap());
            assert_eq!(
                request(&router, "DELETE", &session, Some(A), None).await.0,
                StatusCode::OK
            );
            assert_eq!(
                request(&router, "GET", url, None, None).await.0,
                StatusCode::NOT_FOUND
            );
        }
    })
    .await
    .expect("local reads, writes and saved streaming blocked behind a silent portal");
    assert!(!pending.is_finished());
    let (status, error) = tokio::time::timeout(std::time::Duration::from_secs(10), pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(error["error"]["code"], "portal_timeout");
    assert!(app.portals["one"].try_lock().is_some());
    app.stop().await;
}

#[tokio::test]
async fn retry_checkpoint_after_lease_closure_requires_matching_start_key() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let profile = app.authenticate(A).unwrap().profile;
    let id = app
        .store
        .run(move |db| {
            let (id, _) = db.begin_playback(profile, "movie", "7", "Movie", Some("a:original"))?;
            db.save_playback(id, profile, None, (15, 300, 15, false), true)?;
            Ok::<_, rusqlite::Error>(id)
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    for (client, key, expected) in [
        (B, "original", 404),
        (A, "other", 404),
        (A, "original", 200),
    ] {
        let req = Request::builder()
            .method("PUT")
            .uri(format!("/api/v1/playback/{id}"))
            .header("authorization", format!("Bearer {client}"))
            .header("idempotency-key", key)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"position":90,"duration":300,"played":80}).to_string(),
            ))
            .unwrap();
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status().as_u16(),
            expected
        );
    }
    assert_eq!(
        app.store
            .run(move |db| db.watch_state(profile, "movie", "7"))
            .await
            .unwrap(),
        Some((90, false))
    );
    app.stop().await;
}

#[tokio::test]
async fn details_falls_back_to_catalog_metadata_when_portal_declines_movie_details() {
    use axum::{
        extract::Query, http::StatusCode as AxumStatus, response::IntoResponse, routing::get, Json,
    };
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = calls.clone();
    let fixture_router = Router::new().route(
        "/stalker_portal/server/load.php",
        get(move |Query(query): Query<HashMap<String, String>>| {
            let seen = seen.clone();
            async move {
                let action = query["action"].as_str();
                if action == "get_movie_details" {
                    let id = query["movie_id"].clone();
                    seen.lock().unwrap().push(id.clone());
                    let count = seen
                        .lock()
                        .unwrap()
                        .iter()
                        .filter(|entry| *entry == &id)
                        .count();
                    return match id.as_str() {
                        "7" => Json(json!({"js": []})).into_response(),
                        "9" => Json(json!({"js": false})).into_response(),
                        "11" if count == 1 => (AxumStatus::OK, "not-json").into_response(),
                        "11" => Json(json!({"js": {"name":"Recovered","plot":"Full plot"}}))
                            .into_response(),
                        "12" => (AxumStatus::BAD_GATEWAY, "").into_response(),
                        _ => panic!("unexpected movie_id {id}"),
                    };
                }
                let js = match action {
                    "handshake" => json!({"token":"handshake-token","random":"fixture"}),
                    "get_profile" => json!({"token":"profile-token"}),
                    _ => panic!("unexpected fixture operation {action}"),
                };
                Json(json!({"js": js})).into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let _server = tokio::spawn(async move {
        axum::serve(listener, fixture_router).await.unwrap();
    });
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(&url), None).unwrap();
    let account = app.portals["one"].key.clone();
    app.store.run(move |db| {
        db.category(&account, "movie", "4", "Movies")?;
        db.merge_category(&account, "movie", "4", &[
            Item {
                id: "7".into(), kind: "movie".into(), parent: None, title: "#MayaLo (Tamil)".into(),
                raw: json!({"id":"7","name":"#MayaLo (Tamil)","description":"Movie catalog synopsis","screenshot_uri":"/m7.png"}).to_string(),
                added: None,
            },
            Item {
                id: "11".into(), kind: "movie".into(), parent: None, title: "Transient".into(),
                raw: json!({"id":"11","name":"Transient","description":"Catalog fallback"}).to_string(),
                added: None,
            },
            Item {
                id: "12".into(), kind: "movie".into(), parent: None, title: "Outage".into(),
                raw: json!({"id":"12","name":"Outage","description":"Unreachable"}).to_string(),
                added: None,
            },
        ], true)?;
        db.category(&account, "series", "5", "Series")?;
        db.merge_category(&account, "series", "5", &[
            Item {
                id: "9".into(), kind: "series".into(), parent: None, title: "Pandian Stores".into(),
                raw: json!({"id":"9","name":"Pandian Stores","description":"Series catalog synopsis","screenshot_uri":"/s9.png"}).to_string(),
                added: None,
            },
        ], true)?;
        Ok::<_, rusqlite::Error>(())
    }).await.unwrap();

    let router = api::router(app.clone());
    let (status, movie) = request(
        &router,
        "GET",
        "/api/v1/details?kind=movie&id=7",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(movie["details"]
        .as_str()
        .unwrap()
        .contains("Movie catalog synopsis"));
    assert_eq!(movie["artwork"], format!("{url}/m7.png"));
    // Declined details cache the catalog fallback so reopening does not re-query the portal.
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/details?kind=movie&id=7",
            Some(A),
            None
        )
        .await
        .1,
        movie
    );

    let (status, series) = request(
        &router,
        "GET",
        "/api/v1/details?kind=series&id=9",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(series["details"]
        .as_str()
        .unwrap()
        .contains("Series catalog synopsis"));
    assert_eq!(series["artwork"], format!("{url}/s9.png"));
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/details?kind=series&id=9",
            Some(A),
            None
        )
        .await
        .1,
        series
    );

    // Malformed responses use catalog metadata without poisoning the metadata cache.
    let (status, first) = request(
        &router,
        "GET",
        "/api/v1/details?kind=movie&id=11",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(first["details"]
        .as_str()
        .unwrap()
        .contains("Catalog fallback"));
    let (status, second) = request(
        &router,
        "GET",
        "/api/v1/details?kind=movie&id=11",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(second["details"].as_str().unwrap().contains("Full plot"));

    // Upstream 5xx outages continue to surface as retryable errors when uncached.
    let (status, err) = request(
        &router,
        "GET",
        "/api/v1/details?kind=movie&id=12",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(err["error"]["code"], "portal_http_error");

    assert_eq!(
        calls.lock().unwrap().iter().filter(|id| *id == "7").count(),
        1
    );
    assert_eq!(
        calls.lock().unwrap().iter().filter(|id| *id == "9").count(),
        1
    );
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|id| *id == "11")
            .count(),
        2
    );
    app.stop().await;
}

#[tokio::test]
async fn active_watch_next_refresh_is_profile_scoped_and_asynchronous() {
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config("http://127.0.0.1:9"), None).unwrap();
    let router = api::router(app.clone());
    let (status, _) = request(
        &router,
        "POST",
        "/api/v1/watch-next/refresh",
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, job) = request(
        &router,
        "POST",
        "/api/v1/watch-next/refresh",
        Some(A),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let path = format!("/api/v1/watch-next/refresh/{}", job["id"].as_str().unwrap());
    let (status, _) = request(&router, "DELETE", &path, Some(B), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = request(&router, "DELETE", &path, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    app.stop().await;
}

#[tokio::test]
async fn watch_next_refresh_discovers_new_episodes_of_caught_up_show() {
    use axum::{extract::Query, routing::get, Json};
    use std::collections::HashMap;
    let calls = std::sync::Arc::new(AtomicU64::new(0));
    let counter = calls.clone();
    let fixture_router=Router::new().route("/stalker_portal/server/load.php",get(
        move |Query(query):Query<HashMap<String,String>>|{
            let counter=counter.clone();
            async move{
                let js=match query["action"].as_str(){
                    "handshake"=>json!({"token":"handshake-token","random":"fixture"}),
                    "get_profile"=>json!({"token":"profile-token"}),
                    "get_ordered_list"=>{
                        counter.fetch_add(1,Ordering::Relaxed);
                        if query.get("season_id").is_some_and(|s|s=="0"){
                            json!({"total_items":1,"max_page_items":1,"data":[{"id":"s1","season_id":"s1","name":"Season 1","is_season":true}]})
                        }else{
                            json!({"total_items":2,"max_page_items":2,"data":[
                                {"id":"e1","episode_id":"e1","name":"Old episode","is_episode":true,"series_number":1},
                                {"id":"e2","episode_id":"e2","name":"New episode","is_episode":true,"series_number":2}]})
                        }
                    }
                    other=>panic!("unexpected fixture operation {other}"),
                };
                Json(json!({"js":js}))
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let _server = tokio::spawn(async move {
        axum::serve(listener, fixture_router).await.unwrap();
    });
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(&url), None).unwrap();
    let account = app.portals["one"].key.clone();
    let a = app.authenticate(A).unwrap().profile;
    app.store
        .run(move |db| {
            db.category(&account, "series", "5", "Series")?;
            db.merge_category(
                &account,
                "series",
                "5",
                &[Item {
                    id: "show-1".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Show One".into(),
                    raw:
                        json!({"id":"show-1","movie_id":"series-1","name":"Show One","is_series":1})
                            .to_string(),
                    added: None,
                }],
                true,
            )?;
            db.merge_series(
                &account,
                "series-1",
                &[media_hub_library::EpisodeRecord {
                    watch_id: json!(["series-1", "s1", "e1"]).to_string(),
                    season: "s1".into(),
                    id: "e1".into(),
                    title: "Old episode".into(),
                    season_order: 0,
                    episode_order: 0,
                }],
                true,
            )?;
            db.add_watch_next(a, "series-1")?;
            db.mark_series(a, "series-1", None, None, true)?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    let router = api::router(app.clone());
    assert_eq!(
        request(&router, "GET", "/api/v1/history?view=next", Some(A), None)
            .await
            .1,
        json!([])
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/watch-next/refresh",
            Some(B),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/watch-next/refresh",
            Some(A),
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let (_, rows) =
                request(&router, "GET", "/api/v1/history?view=next", Some(A), None).await;
            if rows[0]["episode"][2] == "e2" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("new episode must reach Watch Next without opening the show");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        request(&router, "GET", "/api/v1/history?view=next", Some(B), None)
            .await
            .1,
        json!([])
    );
    app.stop().await;
}

#[tokio::test]
async fn opening_partial_series_completes_hierarchy_before_marking() {
    use axum::{extract::Query, routing::get, Json};
    use std::collections::HashMap;
    let fixture_router = Router::new().route("/stalker_portal/server/load.php", get(
        |Query(query): Query<HashMap<String, String>>| async move {
            let js = match query["action"].as_str() {
                "handshake" => json!({"token":"handshake-token","random":"fixture"}),
                "get_profile" => json!({"token":"profile-token"}),
                "get_ordered_list" if query.get("season_id").is_some_and(|id| id == "0") =>
                    json!({"total_items":2,"max_page_items":2,"data":[
                        {"id":"s1","season_id":"s1","name":"Season 1","is_season":true},
                        {"id":"s2","season_id":"s2","name":"Season 2","is_season":true}
                    ]}),
                "get_ordered_list" if query.get("season_id").is_some_and(|id| id == "s1") =>
                    json!({"total_items":1,"max_page_items":1,"data":[{"id":"e1","episode_id":"e1","name":"Ep 1","is_episode":true,"series_number":1}]}),
                "get_ordered_list" if query.get("season_id").is_some_and(|id| id == "s2") =>
                    json!({"total_items":1,"max_page_items":1,"data":[{"id":"e2","episode_id":"e2","name":"Ep 2","is_episode":true,"series_number":1}]}),
                other => panic!("unexpected fixture operation {other}"),
            };
            Json(json!({"js": js}))
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let _server = tokio::spawn(async move {
        axum::serve(listener, fixture_router).await.unwrap();
    });
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(&url), None).unwrap();
    let account = app.portals["one"].key.clone();
    let profile = app.authenticate(A).unwrap().profile;
    app.store
        .run(move |db| {
            db.category(&account, "series", "5", "Series")?;
            db.merge_category(
                &account,
                "series",
                "5",
                &[Item {
                    id: "show-1".into(),
                    kind: "series".into(),
                    parent: None,
                    title: "Show One".into(),
                    raw:
                        json!({"id":"show-1","movie_id":"series-1","name":"Show One","is_series":1})
                            .to_string(),
                    added: None,
                }],
                true,
            )?;
            // Cold playback populates only Season 1 without marking series coverage complete.
            let node = |id: &str, title: &str| media_hub_library::SeriesNode {
                id: id.into(),
                title: title.into(),
                number: Some("1".into()),
            };
            db.cache_series_nodes(
                &account,
                "series-1",
                None,
                &[node("s1", "Season 1"), node("s2", "Season 2")],
            )?;
            db.cache_series_nodes(&account, "series-1", Some("s1"), &[node("e1", "Ep 1")])?;
            db.add_watch_next(profile, "series-1")?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();

    let router = api::router(app.clone());
    let (status, next) = request(&router, "GET", "/api/v1/history?view=next", Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(next.as_array().unwrap().len(), 1);
    assert_eq!(next[0]["catalog_id"], "show-1");

    let temporary = "/api/v1/history?view=next&after_series=show-1";
    assert_eq!(
        request(&router, "GET", temporary, Some(A), None).await.1,
        next
    );
    assert_eq!(
        request(&router, "GET", temporary, Some(B), None).await.1[0]["catalog_id"],
        "show-1"
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/history?view=next", Some(B), None)
            .await
            .1,
        json!([])
    );

    let browse = "/api/v1/series?id=show-1&browse=true";
    let (status, cached) = request(&router, "GET", browse, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cached["complete"], false);
    assert_eq!(cached["episodes"].as_array().unwrap().len(), 1);
    assert_eq!(cached["seasons"].as_array().unwrap().len(), 2);
    assert_eq!(next[0]["episode_title"], "Ep 1");
    // Catch up and undo against the cached episode without fetching Season 2.
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch-next",
            Some(A),
            Some(json!({"id":"show-1","action":"latest"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/history?view=next", Some(A), None)
            .await
            .1,
        json!([])
    );
    let (_, partial) = request(&router, "GET", browse, Some(A), None).await;
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["episodes"].as_array().unwrap().len(), 1);
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(
                json!({"kind":"episode","id":"show-1","season":"s1","episode":"e1","watched":false})
            )
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, restored) = request(&router, "GET", "/api/v1/history?view=next", Some(A), None).await;
    assert_eq!(restored[0]["episode_title"], "Ep 1");
    let (status, _) = request(
        &router,
        "POST",
        "/api/v1/series",
        Some(A),
        Some(json!({"id":"show-1","browse":true,"season":"not-authorized"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, job) = request(
        &router,
        "POST",
        "/api/v1/series",
        Some(A),
        Some(json!({"id":"show-1","browse":true,"season":"s2","force":true})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(job["id"].is_string());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let (_, snapshot) = request(&router, "GET", browse, Some(A), None).await;
            if snapshot["seasons"][1]["refresh"]["state"] == "completed" {
                assert_eq!(snapshot["episodes"].as_array().unwrap().len(), 2);
                assert_eq!(snapshot["complete"], true);
                break;
            }
            assert_ne!(
                snapshot["seasons"][1]["refresh"]["state"], "failed",
                "{snapshot}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("selected-season refresh must complete without a whole-show crawl");
    let (status, _) = request(
        &router,
        "POST",
        "/api/v1/series",
        Some(A),
        Some(json!({"id":"show-1","browse":true,"season":"s2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, hierarchy) =
        request(&router, "GET", "/api/v1/series?id=show-1", Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hierarchy["complete"], true);
    assert_eq!(hierarchy["episodes"].as_array().unwrap().len(), 2);

    let (status, body) = request(
        &router,
        "PUT",
        "/api/v1/watch-next",
        Some(A),
        Some(json!({"id": "show-1", "action": "latest"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"updated": true}));

    let (_, after) = request(&router, "GET", "/api/v1/history?view=next", Some(A), None).await;
    assert_eq!(after, json!([]));
    app.stop().await;
}

#[tokio::test]
async fn watch_from_this_episode_completes_partial_series_across_all_seasons() {
    check_partial_start(false).await;
}

#[tokio::test]
async fn watch_from_this_episode_survives_invalid_season_response() {
    check_partial_start(true).await;
}

async fn check_partial_start(invalid_first: bool) {
    use axum::{extract::Query, routing::get, Json};
    use std::collections::HashMap;
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let pending = gate.clone();
    let fixture_router = Router::new().route("/stalker_portal/server/load.php", get(
        move |Query(query): Query<HashMap<String, String>>| {
            let pending=pending.clone();
            async move {
                if query.get("season_id").is_some_and(|id| id=="s1") {pending.notified().await;}
                let js = match query["action"].as_str() {
                    "handshake" => json!({"token":"handshake-token","random":"fixture"}),
                    "get_profile" => json!({"token":"profile-token"}),
                    "get_ordered_list" if invalid_first && query.get("season_id").is_some_and(|id| id=="s1") =>
                        json!({"data":"malformed"}),
                    "get_ordered_list" if query.get("season_id").is_some_and(|id| id == "s1") =>
                        json!({"total_items":2,"max_page_items":2,"data":[
                            {"id":"e1","episode_id":"e1","name":"S1 E1","is_episode":true,"series_number":1},
                            {"id":"e2","episode_id":"e2","name":"S1 E2","is_episode":true,"series_number":2}
                        ]}),
                    "get_ordered_list" if query.get("season_id").is_some_and(|id| id == "s3") =>
                        json!({"total_items":1,"max_page_items":1,"data":[
                            {"id":"e5","episode_id":"e5","name":"S3 E1","is_episode":true,"series_number":1}
                        ]}),
                    other => panic!("unexpected fixture operation {other}"),
                };
                Json(json!({"js": js}))
            }
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let _server = tokio::spawn(async move {
        axum::serve(listener, fixture_router).await.unwrap();
    });
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(&url), None).unwrap();
    let account = app.portals["one"].key.clone();
    let profile = app.authenticate(A).unwrap().profile;
    app.store.run(move |db| {
        db.category(&account, "series", "5", "Series")?;
        db.merge_category(&account, "series", "5", &[Item {
            id: "show-partial".into(), kind: "series".into(), parent: None, title: "Partial Show".into(),
            raw: json!({"id":"show-partial","movie_id":"series-partial","name":"Partial Show","is_series":1}).to_string(),
            added: None,
        }], true)?;
        let node = |id: &str, title: &str| media_hub_library::SeriesNode { id: id.into(), title: title.into(), number: Some("1".into()) };
        // Simulate scoped browse having loaded only Season 2 so far (complete == false), with stale watch state on S3.
        db.cache_series_nodes(&account, "series-partial", None, &[node("s1", "Season 1"), node("s2", "Season 2"), node("s3", "Season 3")])?;
        db.cache_series_nodes(&account, "series-partial", Some("s2"), &[node("e3", "S2 E1"), node("e4", "S2 E2")])?;
        let s3_watch = json!(["series-partial", "s3", "e5"]).to_string();
        db.mark(profile, "episode", &s3_watch, true)?;
        Ok::<_, rusqlite::Error>(())
    }).await.unwrap();

    let router = api::router(app.clone());
    let (status, _) = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(
                json!({"kind": "startfrom", "id": "show-partial", "season": "s2", "episode": "e4"}),
            ),
        ),
    )
    .await
    .expect("watch command waited for the portal");
    assert_eq!(status, StatusCode::OK);

    let current = app
        .reads
        .run(move |db| db.series_status(profile, "series-partial"))
        .await
        .unwrap();
    assert!(!current.complete);
    assert_eq!(
        current
            .episodes
            .iter()
            .map(|e| e.watched)
            .collect::<Vec<_>>(),
        [true, false]
    );
    gate.notify_one();
    // Browse is cache-only. A legacy GET would itself trigger a full refresh.
    let hierarchy = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let (status, hierarchy) = request(
                &router,
                "GET",
                "/api/v1/series?id=show-partial&browse=true",
                Some(A),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            if hierarchy["episodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["id"] == "e5")
            {
                break hierarchy;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("background fill never completed");
    assert_eq!(hierarchy["complete"], !invalid_first);
    if invalid_first {
        // A later successful browse must still apply the saved selection.
        let account = app.portals["one"].key.clone();
        let status = app
            .store
            .run(move |db| {
                let earlier = media_hub_library::SeriesNode {
                    id: "e1".into(),
                    title: "S1 E1".into(),
                    number: None,
                };
                db.cache_series_nodes(&account, "series-partial", Some("s1"), &[earlier])?;
                db.series_status(profile, "series-partial")
            })
            .await
            .unwrap();
        assert_eq!(
            status
                .episodes
                .iter()
                .map(|e| e.watched)
                .collect::<Vec<_>>(),
            [true, true, false, false]
        );
        app.stop().await;
        return;
    }
    let watched: Vec<_> = hierarchy["episodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ep| {
            (
                ep["id"].as_str().unwrap().to_owned(),
                ep["watched"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        watched,
        vec![
            ("e1".to_owned(), true),
            ("e2".to_owned(), true),
            ("e3".to_owned(), true),
            ("e4".to_owned(), false),
            ("e5".to_owned(), false),
        ]
    );
    app.stop().await;
}

// Deterministic production API workload: 6,000 movies and 44,000 other titles,
// with the second upstream page held open. The test never uses a live portal.
#[tokio::test]
async fn large_catalog_progressive_sync_and_warm_reads_under_contention() {
    use axum::{extract::Query, routing::get, Json};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    let pages = Arc::new(Mutex::new(Vec::<usize>::new()));
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let trace = pages.clone();
    let gate = (entered.clone(), release.clone());
    let fixture_router=Router::new().route("/stalker_portal/server/load.php",get(move|Query(q):Query<HashMap<String,String>>|{
        let trace=trace.clone();let gate=gate.clone();
        async move{
            let js=match q["action"].as_str(){
                "handshake"=>json!({"token":"fixture-token","random":"fixture"}),
                "get_profile"=>json!({"token":"fixture-profile"}),
                "get_categories"=>json!([{"id":"4","title":"English Movies"}]),
                "get_ordered_list"=>{
                    let page=q["p"].parse::<usize>().unwrap();
                    trace.lock().unwrap().push(page);
                    if page==2 {gate.0.notify_one();gate.1.notified().await;}
                    let data=(0..100).map(|i|{
                        let n=(page-1)*100+i;
                        json!({"id":format!("{n:05}"),"name":format!("English movie {n:05}"),"category_id":"4"})
                    }).collect::<Vec<_>>();
                    json!({"total_items":6000,"max_page_items":100,"data":data})
                }
                _=>panic!("Unexpected fixture operation")
            };
            Json(json!({"js":js}))
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let worker = tokio::spawn(async move { axum::serve(listener, fixture_router).await.unwrap() });
    let fixture = Fixture::new();
    let cfg = fixture.config(&url);
    let app = App::new_for_test(cfg.clone(), None).unwrap();
    let router = api::router(app.clone());
    let account = app.portals["one"].key.clone();
    app.store
        .run(move |db| {
            db.category(&account, "series", "other", "Other series")?;
            let rows = (0..44_000)
                .map(|n| Item {
                    id: format!("{n:05}"),
                    kind: "series".into(),
                    title: format!("Other series {n:05}"),
                    parent: None,
                    raw: "{}".into(),
                    added: None,
                })
                .collect::<Vec<_>>();
            db.merge_category(&account, "series", "other", &rows, true)
        })
        .await
        .unwrap();
    assert_eq!(
        request(
            &router,
            "POST",
            "/api/v1/catalog/refresh",
            Some(A),
            Some(json!({"kind":"movie"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let body = json!({"kind":"movie","category":"4","intent":"browse"});
    let (status, first) = request(
        &router,
        "POST",
        "/api/v1/catalog/sync",
        Some(A),
        Some(body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .unwrap();
    let (status, second) =
        request(&router, "POST", "/api/v1/catalog/sync", Some(B), Some(body)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let job = |value: &Value| format!("/api/v1/catalog/sync/{}", value["id"].as_str().unwrap());
    assert_ne!(job(&first), job(&second));
    assert_eq!(
        request(&router, "GET", &job(&first), Some(B), None).await.0,
        StatusCode::NOT_FOUND
    );
    let index = "/api/v1/catalog/index?kind=movie&category=4&pin_favorites=false";
    tokio::time::timeout(Duration::from_secs(3), async {
        let (status, partial) = request(&router, "GET", index, Some(A), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(partial["available"], 100);
        assert_eq!(partial["complete"], false);
        assert_eq!(
            request(
                &router,
                "GET",
                "/api/v1/search?q=English%20movie%2000099",
                Some(A),
                None
            )
            .await
            .1["items"][0]["id"],
            "00099"
        );
        assert_eq!(
            request(
                &router,
                "PUT",
                "/api/v1/favorites",
                Some(A),
                Some(json!({"kind":"movie","id":"00099","value":true}))
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            request(&router, "DELETE", &job(&first), Some(A), None)
                .await
                .0,
            StatusCode::OK
        );
    })
    .await
    .expect("local reads and job withdrawal must not wait for upstream page");
    assert_eq!(*pages.lock().unwrap(), vec![1, 2]);
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let (status, value) = request(&router, "GET", &job(&second), Some(B), None).await;
            assert_eq!(status, StatusCode::OK);
            if value["state"] == "completed" {
                assert_eq!(value["count"], 6000);
                break;
            }
            assert!(
                value["state"] == "queued" || value["state"] == "running",
                "{value}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("complete 6,000-title fixture");
    assert_eq!(*pages.lock().unwrap(), (1..=60).collect::<Vec<_>>());
    drop(router);
    app.stop().await;
    drop(app);
    worker.abort();
    let app = App::new_for_test(cfg, None).unwrap();
    let router = api::router(app.clone());
    let (status, full) = request(&router, "GET", index, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full["available"], 6000);
    assert_eq!(full["complete"], true);
    assert_eq!(full["items"][5999]["id"], "05999");
    let slice_path = format!(
        "{index}&offset=5900&limit=100&revision={}",
        full["revision"].as_str().unwrap()
    );
    let (status, slice) = request(&router, "GET", &slice_path, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(slice["items"].as_array().unwrap().len(), 100);
    assert_eq!(slice["items"][99]["id"], "05999");
    assert_eq!(slice["next_offset"], Value::Null);
    assert_eq!(
        request(&router, "GET", &format!("{index}&limit=0"), Some(A), None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            "GET",
            &format!("{index}&revision={}", "0".repeat(64)),
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let batch = json!({"kind":"movie","category":"4","pin_favorites":false,"revision":full["revision"],"ids":["05999","00099"]});
    let (_, cards) = request(
        &router,
        "POST",
        "/api/v1/catalog/items",
        Some(A),
        Some(batch),
    )
    .await;
    assert_eq!(cards["items"][0]["id"], "05999");
    assert_eq!(cards["items"][1]["favorite"], true);
    let mut samples = Vec::new();
    for _ in 0..50 {
        let start = Instant::now();
        let (status, value) = request(
            &router,
            "GET",
            "/api/v1/search?q=English%20movie%2005999&kind=movie",
            Some(A),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(value["items"][0]["id"], "05999");
        samples.push(start.elapsed().as_micros());
    }
    samples.sort_unstable();
    println!(
        "fixture warm search n=50 p50={}us p95={}us max={}us compact_bytes={}",
        samples[24],
        samples[47],
        samples[49],
        full.to_string().len()
    );
    let large="/api/v1/catalog?kind=series&category=other&window=true&offset=43900&limit=100&pin_favorites=false";
    let (status, window) = request(&router, "GET", large, Some(A), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(window["total"], 44000);
    assert_eq!(window["items"][99]["id"], "43999");
    let token = window["revision"].as_str().unwrap();
    let (status,first)=request(&router,"GET",&format!("/api/v1/catalog?kind=series&category=other&window=true&offset=0&limit=100&pin_favorites=false&revision={token}"),Some(A),None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["items"][0]["id"], "00000");
    assert_eq!(
        request(
            &router,
            "GET",
            "/api/v1/catalog?kind=series&category=other&window=true&q=43999",
            Some(A),
            None
        )
        .await
        .1["total"],
        1
    );
    assert_eq!(
        request(
            &router,
            "GET",
            &format!("{large}&revision={}", "0".repeat(64)),
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let broad_search_started = Instant::now();
    let (status, search) = request(
        &router,
        "GET",
        "/api/v1/search?q=Other%20series&kind=series&window=true&offset=43900&limit=100",
        Some(A),
        None,
    )
    .await;
    assert!(
        broad_search_started.elapsed() < Duration::from_secs(5),
        "cold broad FTS projection regressed: {:?}",
        broad_search_started.elapsed()
    );
    println!(
        "fixture cold broad search {:?}",
        broad_search_started.elapsed()
    );
    assert_eq!(status, StatusCode::OK);
    assert_eq!(search["total"], 44000);
    assert_eq!(search["items"][99]["id"], "43999");
    let revision = search["revision"].as_str().unwrap();
    let mut broad_samples = Vec::new();
    for n in 0..50 {
        let offset = if n % 2 == 0 { 0 } else { 43900 };
        let path=format!("/api/v1/search?q=Other%20series&kind=series&window=true&offset={offset}&limit=100&revision={revision}");
        let started = Instant::now();
        let (status, page) = request(&router, "GET", &path, Some(A), None).await;
        broad_samples.push(started.elapsed());
        assert_eq!(status, StatusCode::OK);
        assert_eq!(page["total"], 44000);
        assert_eq!(page["items"][0]["id"], format!("{offset:05}"));
    }
    broad_samples.sort_unstable();
    println!(
        "fixture warm broad search n=50 p50={:?} p95={:?} max={:?}",
        broad_samples[24], broad_samples[47], broad_samples[49]
    );
    assert!(
        broad_samples[47] < Duration::from_millis(100),
        "warm broad search p95 regressed: {:?}",
        broad_samples[47]
    );
    let (status, favs) = request(
        &router,
        "GET",
        "/api/v1/favorites?window=true&offset=0&limit=100&q=00099",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(favs["total"], 1);
    assert_eq!(favs["items"][0]["id"], "00099");
    let coverage = request(
        &router,
        "GET",
        "/api/v1/catalog/status?kind=movie&category=4",
        Some(A),
        None,
    )
    .await
    .1;
    assert_eq!(coverage["complete"], true);
    assert_eq!(coverage["available"], 6000);
    assert_eq!(
        pages.lock().unwrap().len(),
        60,
        "offline reads must not call portal"
    );
    app.stop().await;
}

#[tokio::test]
async fn switching_provider_keeps_colliding_catalog_ids_and_progress_separate() {
    let fixture = Fixture::new();
    let cfg = fixture.config("http://127.0.0.1:9");
    let app = App::new_for_test(cfg.clone(), None).unwrap();
    let router = api::router(app.clone());
    async fn seed(app: &crate::state::Shared, title: &str) {
        let grant = app
            .bind_catalog(app.authenticate(A).unwrap())
            .await
            .ok()
            .expect("bind provider scope");
        let account = grant.catalog_account().to_owned();
        let title = title.to_owned();
        app.store
            .run(move |db| {
                db.category(&account, "movie", "4", "Movies")?;
                db.merge_category(
                    &account,
                    "movie",
                    "4",
                    &[Item {
                        id: "7".into(),
                        kind: "movie".into(),
                        parent: None,
                        title,
                        raw: "{}".into(),
                        added: None,
                    }],
                    true,
                )
            })
            .await
            .unwrap();
    }
    seed(&app, "Provider A").await;
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/watch",
            Some(A),
            Some(json!({"kind":"movie","id":"7","watched":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let edit =
        |url: &str| json!({"label":"Fixture","url":url,"mac":"02:00:00:00:00:01","mag520":false});
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/portals/one",
            Some(A),
            Some(edit("http://127.0.0.1:99"))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
            .await
            .1["items"],
        json!([])
    );
    seed(&app, "Provider B").await;
    let b = request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
        .await
        .1;
    assert_eq!(b["items"][0]["title"], "Provider B");
    assert_eq!(b["items"][0]["watched"], false);
    assert_eq!(
        request(
            &router,
            "PUT",
            "/api/v1/portals/one",
            Some(A),
            Some(edit("http://127.0.0.1:9"))
        )
        .await
        .0,
        StatusCode::OK
    );
    let a = request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
        .await
        .1;
    assert_eq!(a["items"][0]["title"], "Provider A");
    assert_eq!(a["items"][0]["watched"], true);
    drop(router);
    app.stop().await;
    drop(app);
    let app = App::new_for_test(cfg, None).unwrap();
    let router = api::router(app.clone());
    let a = request(&router, "GET", "/api/v1/catalog?kind=movie", Some(A), None)
        .await
        .1;
    assert_eq!(a["items"][0]["title"], "Provider A");
    assert_eq!(a["items"][0]["watched"], true);
    app.stop().await;
}

#[tokio::test]
async fn interrupted_scan_resumes_and_failed_warm_refresh_keeps_snapshot() {
    use axum::{extract::Query, response::IntoResponse, routing::get, Json};
    use std::{
        collections::HashMap,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        time::Duration,
    };
    let trace = Arc::new(Mutex::new(Vec::<usize>::new()));
    let pause = Arc::new(AtomicBool::new(true));
    let fail = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let fixture_state = (
        trace.clone(),
        pause.clone(),
        fail.clone(),
        entered.clone(),
        release.clone(),
    );
    let fixture_router=Router::new().route("/stalker_portal/server/load.php",get(move|Query(q):Query<HashMap<String,String>>|{
        let (trace,pause,fail,entered,release)=fixture_state.clone();
        async move{
            let js=match q["action"].as_str(){
                "handshake"=>json!({"token":"fixture-token","random":"fixture"}),
                "get_profile"=>json!({"token":"fixture-profile"}),
                "get_categories"=>json!([{"id":"4","title":"Movies"}]),
                "get_ordered_list"=>{
                    let p=q["p"].parse::<usize>().unwrap();
                    trace.lock().unwrap().push(p);
                    if p==2&&pause.swap(false,Ordering::SeqCst){entered.notify_one();release.notified().await;}
                    if p==3&&fail.load(Ordering::SeqCst){return StatusCode::SERVICE_UNAVAILABLE.into_response();}
                    json!({"total_items":3,"max_page_items":1,"data":[{"id":p.to_string(),"name":format!("Movie {p}"),"category_id":"4"}]})
                }
                _=>panic!("Unexpected fixture operation")
            };
            Json(json!({"js":js})).into_response()
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let worker = tokio::spawn(async move { axum::serve(listener, fixture_router).await.unwrap() });
    let fixture = Fixture::new();
    let cfg = fixture.config(&url);
    let app = App::new_for_test(cfg.clone(), None).unwrap();
    let router = api::router(app.clone());
    let refresh = "/api/v1/catalog/refresh";
    let payload = json!({"kind":"movie","category":"4"});
    let index = "/api/v1/catalog/index?kind=movie&category=4";
    assert_eq!(
        request(
            &router,
            "POST",
            refresh,
            Some(A),
            Some(json!({"kind":"movie"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, job) = request(
        &router,
        "POST",
        "/api/v1/catalog/sync",
        Some(A),
        Some(json!({"kind":"movie","category":"4","intent":"browse"})),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .unwrap();
    assert_eq!(
        request(
            &router,
            "DELETE",
            &format!("/api/v1/catalog/sync/{}", job["id"].as_str().unwrap()),
            Some(A),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if request(&router, "GET", index, Some(A), None).await.1["available"] == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(*trace.lock().unwrap(), vec![1, 2]);
    drop(router);
    app.stop().await;
    drop(app);
    let app = App::new_for_test(cfg, None).unwrap();
    let router = api::router(app.clone());
    assert_eq!(
        request(&router, "GET", index, Some(A), None).await.1["available"],
        2
    );
    assert_eq!(
        request(&router, "POST", refresh, Some(A), Some(payload.clone()))
            .await
            .1["count"],
        3
    );
    assert_eq!(
        *trace.lock().unwrap(),
        vec![1, 2, 2, 3],
        "restart must validate the boundary instead of reloading page one"
    );
    let before = request(&router, "GET", index, Some(A), None).await.1;
    assert_eq!(before["complete"], true);
    fail.store(true, Ordering::SeqCst);
    let (status, _) = request(&router, "POST", refresh, Some(A), Some(payload)).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let after = request(&router, "GET", index, Some(A), None).await.1;
    assert_eq!(
        before, after,
        "failed final page must not replace the committed snapshot"
    );
    app.stop().await;
    worker.abort();
}

#[tokio::test]
async fn continue_watching_and_history_episodes_return_parent_series_artwork() {
    let portal_url = "https://portal.example.invalid/stalker_portal/server/load.php";
    let fixture = Fixture::new();
    let app = App::new_for_test(fixture.config(portal_url), None).unwrap();
    let account = app.portals["one"].key.clone();
    let profile = app.authenticate(A).unwrap().profile;
    app.store.run(move |db| {
        db.category(&account, "series", "5", "Series")?;
        db.merge_category(&account, "series", "5", &[Item {
            id: "catalog-show".into(), kind: "series".into(), parent: None, title: "Show".into(),
            raw: json!({"id":"catalog-show","movie_id":"series-1","screenshot_uri":"/show.png","cmd":"secret-cmd"}).to_string(),
            added: None,
        }], true)?;
        let watch_id = json!(["series-1", "1", "1"]).to_string();
        db.merge_series(&account, "series-1", &[media_hub_library::EpisodeRecord {
            watch_id: watch_id.clone(), season: "1".into(), id: "1".into(),
            title: "Episode 1".into(), season_order: 0, episode_order: 0,
        }], true)?;
        let (session, _) = db.begin_playback(profile, "episode", &watch_id, "Episode 1", None)?;
        db.save_playback(session, profile, None, (45, 100, 45, false), true)?;
        Ok::<_, rusqlite::Error>(())
    }).await.unwrap();

    let router = api::router(app.clone());
    for path in ["/api/v1/history?view=resume", "/api/v1/history"] {
        let (status, body) = request(&router, "GET", path, Some(A), None).await;
        assert_eq!(status, StatusCode::OK);
        let row = &body.as_array().unwrap()[0];
        assert_eq!(row["catalog_id"], "catalog-show");
        assert_eq!(row["item"]["kind"], "episode");
        assert_eq!(
            row["item"]["artwork"],
            "https://portal.example.invalid/show.png"
        );
        assert!(!row.to_string().contains("secret-cmd"));
    }
    let (status, paged) = request(
        &router,
        "GET",
        "/api/v1/history?view=recent&offset=0&kind=series",
        Some(A),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        paged["items"][0]["item"]["artwork"],
        "https://portal.example.invalid/show.png"
    );
    app.stop().await;
}
