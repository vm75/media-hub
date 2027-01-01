//! Synthetic Stalker replies modeled on the Python reference tests and the
//! sanitized request shapes in docs/PROTOCOL.md.
use media_hub_providers::stalker::{ClientOptions, Config, Device, Error, Kind, Stalker};
use reqwest::Url;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

struct Request {
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
}

impl Request {
    fn read(socket: &TcpStream) -> Self {
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut first = line.split_whitespace();
        assert_eq!(first.next(), Some("GET"));
        let url = Url::parse(&format!("http://fixture.invalid{}", first.next().unwrap())).unwrap();
        let mut headers = BTreeMap::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        Self {
            path: url.path().into(),
            query: url.query_pairs().into_owned().collect(),
            headers,
        }
    }

    fn action(&self, module: &str, action: &str) {
        self.query(&[
            ("type", module),
            ("action", action),
            ("JsHttpRequest", "1-xml"),
        ]);
    }

    fn query(&self, pairs: &[(&str, &str)]) {
        for (key, value) in pairs {
            assert_eq!(
                self.query.get(*key).map(String::as_str),
                Some(*value),
                "{key}"
            );
        }
    }

    fn header(&self, key: &str, value: &str) {
        assert_eq!(
            self.headers.get(key).map(String::as_str),
            Some(value),
            "{key}"
        );
    }
}

struct Step {
    verify: Box<dyn FnOnce(Request) + Send>,
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    body: String,
}

impl Step {
    fn response(
        verify: impl FnOnce(Request) + Send + 'static,
        status: u16,
        body: impl Into<String>,
    ) -> Self {
        Self {
            verify: Box::new(verify),
            status,
            headers: vec![],
            body: body.into(),
        }
    }

    fn api(module: &'static str, action: &'static str, js: Value) -> Self {
        Self::response(
            move |request| request.action(module, action),
            200,
            json!({"js":js}).to_string(),
        )
    }

    fn check(mut self, verify: impl FnOnce(Request) + Send + 'static) -> Self {
        let original = self.verify;
        self.verify = Box::new(move |request| {
            let copy = Request {
                path: request.path.clone(),
                query: request.query.clone(),
                headers: request.headers.clone(),
            };
            original(copy);
            verify(request);
        });
        self
    }

    fn header(mut self, key: &'static str, value: &'static str) -> Self {
        self.headers.push((key, value));
        self
    }
}

struct Fixture {
    url: Url,
    worker: JoinHandle<()>,
}

impl Fixture {
    fn start(steps: Vec<Step>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind HTTP fixture");
        listener.set_nonblocking(true).unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let worker = thread::spawn(move || {
            for (index, step) in steps.into_iter().enumerate() {
                let deadline = Instant::now() + Duration::from_secs(8);
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(e) => panic!("missing fixture request {index}: {e}"),
                    }
                };
                (step.verify)(Request::read(&socket));
                write!(
                    socket,
                    "HTTP/1.1 {} Fixture\r\nConnection: close\r\nContent-Length: {}\r\n",
                    step.status,
                    step.body.len()
                )
                .unwrap();
                for (key, value) in step.headers {
                    write!(socket, "{key}: {value}\r\n").unwrap();
                }
                write!(socket, "\r\n{}", step.body).unwrap();
            }
        });
        Self { url, worker }
    }

    fn portal(&self, device: Device) -> Stalker {
        Stalker::new(Config {
            endpoint: self.url.clone(),
            mac: "02:00:00:00:00:01".into(),
            serial: "FIXTURESERIAL".into(),
            device_id: "a".repeat(64),
            device_id2: "Ab".repeat(32),
            timezone: "America/Los_Angeles".into(),
            user_agent: "fixture-api".into(),
            device,
            options: ClientOptions {
                hw_version: Some("fixture-hw".into()),
                image_version: Some("221".into()),
                portal_version: Some("5.6.11".into()),
                media_user_agent: Some("fixture-media".into()),
            },
        })
        .unwrap()
    }

    fn finish(self) {
        self.worker.join().unwrap();
    }
}

fn mag520() -> Device {
    Device::Mag520 {
        signature: "fixture-signature".into(),
        prehash: "c".repeat(40),
        hw_version_2: "fixture-hardware-id".into(),
        adid: "fixture-adid".into(),
    }
}

fn handshake(token: &str) -> Step {
    Step::api(
        "stb",
        "handshake",
        json!({"token": token, "random": "ServerChallenge"}),
    )
}

fn profile(token: &str) -> Step {
    Step::api("stb", "get_profile", json!({"token": token}))
}

fn ordered(module: &'static str, total: usize, size: usize, rows: Value) -> Step {
    Step::api(
        module,
        "get_ordered_list",
        json!({"total_items":total.to_string(), "max_page_items":size, "data":rows}),
    )
}

#[tokio::test]
async fn mag520_bootstrap_initializes_once_and_uses_the_same_session_for_live_playback() {
    let fixture = Fixture::start(vec![
        Step::response(|r| {
            assert_eq!(r.path, "/");
            assert!(!r.headers.contains_key("cookie"));
            r.header("upgrade-insecure-requests", "1");
        }, 302, "").header("Location", "/custom/c/index.html"),
        Step::response(|r| assert_eq!(r.path, "/custom/c/index.html"), 200, r#"
            <!-- <script src="comment.js"></script> -->
            <SCRIPT data-test="src=bogus.js" SRC='main.js?foo=1&amp;bar=2'></SCRIPT>
            <script src="main.js?foo=1&amp;bar=2"></script>
            <script src="https://other.invalid/external.js"></script>
            <script src="/custom/server/load.php?action=set_fav"></script>
        "#),
        Step::response(|r| {
            assert_eq!(r.path, "/custom/server/api/load_js.php");
            assert!(!r.headers.contains_key("cookie"));
        }, 200, ""),
        Step::response(|r| {
            assert_eq!(r.path, "/custom/c/main.js");
            r.query(&[("foo", "1"), ("bar", "2")]);
        }, 200, ""),
        Step::api("stb", "get_types_list", json!([])).check(|r| {
            assert_eq!(r.path, "/custom/server/load.php");
            assert!(!r.headers.contains_key("cookie"));
        }),
        handshake("handshake-token").check(|r| {
            r.query(&[("token", ""), ("prehash", &"c".repeat(40))]);
            r.header("cookie", "mac=02%3A00%3A00%3A00%3A00%3A01; stb_lang=en; timezone=America%2FLos_Angeles; adid=fixture-adid");
            assert!(!r.headers.contains_key("authorization"));
        }),
        profile("profile-token").check(|r| {
            r.header("authorization", "Bearer handshake-token");
            r.header("x-user-agent", "Model: MAG520; Link: WiFi");
            r.header("user-agent", "fixture-api");
            r.query(&[("stb_type","MAG520"), ("hw_version","fixture-hw"), ("image_version","221"), ("device_id2", &"Ab".repeat(32))]);
            assert!(r.query["ver"].contains("PORTAL version: 5.6.11;"));
            let metrics: Value = serde_json::from_str(&r.query["metrics"]).unwrap();
            assert_eq!(metrics["random"], "ServerChallenge");
            assert_eq!(metrics["uid"], "a".repeat(64));
        }),
        Step::api("stb", "get_localization", json!({})),
        Step::api("stb", "get_preload_images", json!({})).check(|r| r.query(&[("gmode","720")])),
        Step::api("itv", "get_epg_info", json!({})).check(|r| r.query(&[("period","5")])),
        Step::api("stb", "get_modules", json!({})),
        Step::api("itv", "get_all_channels", json!({"data":[
            {"id":"42","name":"News","tv_genre_id":"8, 9","cmd":"ffrt http:///ch/42"},
            {"id":"43","name":"Weather","tv_genre_id":"7"}
        ]})).check(|r| r.query(&[("force_ch_link_check","")])),
        Step::api("watchdog", "get_events", json!({})).check(|r| r.query(&[("init","1")])),
        Step::api("itv", "get_fav_ids", json!(["42"])),
        Step::api("remote_pvr", "get_active_recordings", json!([])),
        Step::api("itv", "get_all_fav_channels", json!({"data":[]})),
        Step::api("itv", "get_genres", json!([{"id":"8","title":"News"}])),
        Step::api("account_info", "get_main_info", json!({})),
        Step::api("account_info", "get_payment_info", json!({})),
        Step::api("account_info", "get_agreement_info", json!({})),
        Step::api("account_info", "get_terms_info", json!({})),
        Step::api("itv", "create_link", json!({"cmd":"ffrt https://media.invalid/live.m3u8?token=x%2By"})).check(|r| {
            r.header("authorization", "Bearer profile-token");
            r.query(&[("cmd","ffrt http:///ch/42"),("series",""),("forced_storage","0"),("disable_ad","0"),("download","0"),("force_ch_link_check","0")]);
        }),
        Step::api("itv", "set_last_id", json!(true)).check(|r| r.query(&[("id","42")])),
        Step::api("watchdog", "get_events", json!({})).check(|r| r.query(&[("init","0")])),
        Step::api("itv", "get_all_channels", json!({"data":[
            {"id":"44","name":"New channel","tv_genre_id":8}
        ]})),
    ]);
    let mut portal = fixture.portal(mag520());
    assert_eq!(portal.categories(Kind::Live).await.unwrap()[0]["id"], "8");
    let rows = portal.catalog_rows(Kind::Live, "8").await.unwrap();
    assert_eq!(rows.len(), 1);
    let playback = portal
        .resolve_channel("42", rows[0]["cmd"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(
        playback.url.as_str(),
        "https://media.invalid/live.m3u8?token=x%2By"
    );
    assert_eq!(playback.media_user_agent, "fixture-media");
    portal.poll_events().await.unwrap();
    portal.refresh_live_catalog().await;
    let rows = portal.catalog_rows(Kind::Live, "8").await.unwrap();
    assert_eq!(rows[0]["id"], "44");
    fixture.finish();
}

#[tokio::test]
async fn cross_origin_bootstrap_redirect_is_rejected_before_authentication() {
    let fixture = Fixture::start(vec![Step::response(|r| assert_eq!(r.path, "/"), 302, "")
        .header("Location", "http://127.0.0.2/elsewhere")]);
    let mut portal = fixture.portal(mag520());
    assert!(matches!(portal.authenticate().await, Err(Error::Response("portal page redirected outside the configured origin or to a URL with embedded credentials"))));
    fixture.finish();
}

#[tokio::test]
async fn generic_404_handshake_and_auth_refresh_are_bounded() {
    let fixture = Fixture::start(vec![
        Step::response(
            |r| {
                r.action("stb", "handshake");
                r.query(&[("token", "")]);
            },
            404,
            "",
        ),
        Step::api("stb", "handshake", json!({"token":"temporary"})).check(|r| {
            let token = &r.query["token"];
            assert_eq!(token.len(), 32);
            assert!(token
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()));
            assert_eq!(
                r.query["prehash"],
                format!("{:x}", Sha1::digest(token.as_bytes()))
            );
        }),
        profile("first").check(|r| {
            r.header("authorization", "Bearer temporary");
            r.header(
                "cookie",
                "mac=02%3A00%3A00%3A00%3A00%3A01; stb_lang=en; timezone=America/Los_Angeles",
            );
            let metrics: Value = serde_json::from_str(&r.query["metrics"]).unwrap();
            let random = metrics["random"].as_str().unwrap();
            assert_eq!(random.len(), 40);
            assert!(random.bytes().all(|b| b.is_ascii_hexdigit()));
        }),
        Step::api(
            "vod",
            "get_categories",
            json!({"error":false,"message":"Authorization failed."}),
        )
        .check(|r| r.header("authorization", "Bearer first")),
        handshake("second-handshake"),
        profile("second"),
        Step::api(
            "vod",
            "get_categories",
            json!([{"id":"4","title":"Movies"}]),
        )
        .check(|r| {
            r.header("authorization", "Bearer second");
            assert!(r.headers["cookie"].ends_with("; token=second"));
        }),
        Step::response(|r| r.action("vod", "get_categories"), 503, ""),
        Step::response(
            |r| r.action("vod", "get_categories"),
            200,
            "<html>internal secret</html>",
        ),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    assert_eq!(portal.categories(Kind::Movie).await.unwrap().len(), 1);
    assert_eq!(
        portal
            .categories(Kind::Movie)
            .await
            .unwrap_err()
            .to_string(),
        "unexpected portal response: HTML instead of JSON"
    );
    fixture.finish();
}

#[tokio::test]
async fn ordered_lists_preserve_order_filter_kinds_and_reject_incomplete_hierarchies() {
    let fixture = Fixture::start(vec![
        handshake("handshake"), profile("profile"),
        ordered("vod",4,2,json!([{"id":"1","name":"Movie"}, {"id":"2","name":"Series","is_series":"true"}]))
            .check(|r| r.query(&[("category","42"),("p","1")])),
        ordered("vod",4,2,json!([{"id":"2","name":"Series","is_series":"true"}, {"id":"3","name":"Series 2","is_series":1}]))
            .check(|r| r.query(&[("category","42"),("p","2")])),
        ordered("vod",3,2,json!([{"id":"101","season_number":1}, {"id":"102","season_number":2}]))
            .check(|r| r.query(&[("movie_id","2"),("season_id","0"),("episode_id","0"),("p","1")])),
        ordered("vod",3,2,json!([{"id":"103","season_number":3}])),
        ordered("vod",3,2,json!([{"id":"200","series_number":1},{"id":"201","series_number":2}]))
            .check(|r| r.query(&[("movie_id","2"),("season_id","101"),("p","1")])),
        ordered("vod",3,2,json!([])).check(|r| r.query(&[("p","2")])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    let titles = portal.catalog_rows(Kind::Series, "42").await.unwrap();
    assert_eq!(
        titles
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["2", "3"]
    );
    let seasons = portal.series_entries("2", None).await.unwrap();
    assert_eq!(
        seasons
            .iter()
            .map(|season| season.id.as_str())
            .collect::<Vec<_>>(),
        ["101", "102", "103"]
    );
    assert!(matches!(
        portal.series_entries("2", Some("101")).await,
        Err(Error::Response("incomplete ordered list"))
    ));
    fixture.finish();
}

#[tokio::test]
async fn conflicting_catalog_identity_does_not_authorize_reconciliation() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        ordered(
            "vod",
            4,
            2,
            json!([{"id":"1","name":"One"},{"id":"2","name":"Two"}]),
        ),
        ordered(
            "vod",
            4,
            2,
            json!([{"id":"2","name":"Changed"},{"id":"3","name":"Three"}]),
        ),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    assert!(matches!(
        portal.catalog_rows(Kind::Movie, "42").await,
        Err(Error::Response("catalog duplicate identity"))
    ));
    fixture.finish();
}

#[tokio::test]
async fn vod_favorites_verify_mutations_and_refuse_unfiltered_reads() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        ordered("vod", 2, 1, json!([{"id":"9","fav":1}]))
            .check(|r| r.query(&[("category", "*"), ("fav", "1"), ("p", "1")])),
        ordered("vod", 2, 1, json!([{"id":"10","fav":"true"}])).check(|r| r.query(&[("p", "2")])),
        Step::api("vod", "del_fav", json!(true)).check(|r| r.query(&[("video_id", "10")])),
        ordered("vod", 1, 1, json!([{"id":"9","fav":true}])),
        ordered("vod", 30_000, 14, json!([{"id":"8","fav":0}])),
        Step::api("itv", "get_fav_ids", json!(["9", "22"])),
        Step::response(
            |r| {
                r.action("itv", "set_fav");
                r.query(&[("fav_ch", "22")]);
            },
            503,
            "",
        ),
        Step::api("itv", "get_fav_ids", json!(["9", "22"])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    let ids = portal.toggle_favorite(Kind::Movie, "10").await.unwrap();
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["9"]);
    assert!(matches!(
        portal.toggle_favorite(Kind::Movie, "8").await,
        Err(Error::Response("invalid VOD favourites list"))
    ));
    assert!(
        matches!(portal.toggle_favorite(Kind::Live,"9").await, Err(Error::Http(status)) if status.as_u16() == 503)
    );
    fixture.finish();
}

#[tokio::test]
async fn favorite_catalog_loads_live_and_vod_titles_without_browsing_categories() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        Step::api("itv", "get_fav_ids", json!(["9"])),
        Step::api(
            "itv",
            "get_all_fav_channels",
            json!({"data":[
                {"id":"9","name":"News","tv_genre_id":"3"},
                {"id":"10","name":"Unfavorited channel"}
            ]}),
        )
        .check(|request| request.query(&[("fav", "1")])),
        ordered(
            "vod",
            2,
            14,
            json!([
                {"id":"10","name":"Film","fav":1,"movie_id":"20"},
                {"id":"11","name":"Series","fav":1,"is_series":1}
            ]),
        )
        .check(|request| request.query(&[("category", "*"), ("fav", "1")])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    let (ids, rows) = portal.favorite_catalog(Kind::Live).await.unwrap();
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["9"]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1["name"], "News");
    let (ids, rows) = portal.favorite_catalog(Kind::Movie).await.unwrap();
    assert_eq!(ids.into_iter().collect::<Vec<_>>(), ["11", "20"]);
    assert!(matches!(
        rows.as_slice(),
        [(Kind::Movie, _), (Kind::Series, _)]
    ));
    fixture.finish();
}

#[tokio::test]
async fn episode_file_fallback_and_cleanup_keep_the_signed_query_intact() {
    let fixture = Fixture::start(vec![
        Step::response(|r| assert_eq!(r.path, "/"), 404, ""),
        Step::api("stb", "get_types_list", json!([])),
        handshake("handshake"),
        profile("profile"),
        ordered(
            "vod",
            1,
            14,
            json!([{"id":"333","is_file":true,"cmd":"ffmpeg https://media.invalid/source"}]),
        )
        .check(|r| {
            r.query(&[
                ("movie_id", "2"),
                ("season_id", "102"),
                ("episode_id", "201"),
                ("p", "1"),
                ("category", "*"),
                ("sortby", "added"),
            ])
        }),
        Step::api("vod", "create_link", json!({"error":"invalid file"})).check(|r| {
            r.query(&[
                ("cmd", "ffmpeg https://media.invalid/source"),
                ("series", "7"),
            ])
        }),
        Step::api(
            "vod",
            "create_link",
            json!({"cmd":"ffmpeg https://media.invalid/episode?token=x%2By&e=123"}),
        )
        .check(|r| {
            r.query(&[
                ("cmd", "/media/file_333.mpg"),
                ("series", "7"),
                ("forced_storage", ""),
            ])
        }),
        Step::response(
            |r| {
                r.action("vod", "del_link");
                r.query(&[
                    ("item", "ffmpeg https://media.invalid/episode?token=x%2By"),
                    ("e", "123"),
                ]);
            },
            503,
            "",
        ),
        Step::api("vod", "set_not_ended", json!(true)).check(|r| {
            r.query(&[
                ("video_id", "2"),
                ("file_id", "333"),
                ("series", "7"),
                ("end_time", "41"),
            ])
        }),
    ]);
    let mut portal = fixture.portal(mag520());
    let link = portal
        .resolve_video("2", Some("102"), Some("201"), Some("7"))
        .await
        .unwrap();
    assert_eq!(link.file_id.as_deref(), Some("333"));
    assert_eq!(
        link.url.as_str(),
        "https://media.invalid/episode?token=x%2By&e=123"
    );
    assert!(
        matches!(portal.finish_playback(&link,Some(41)).await, Err(Error::Http(status)) if status.as_u16() == 503)
    );
    fixture.finish();
}

#[tokio::test]
async fn live_favorite_replacement_preserves_provider_order() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        Step::api("itv", "get_fav_ids", json!(["22", "9"])),
        Step::api("itv", "set_fav", json!(true)).check(|r| r.query(&[("fav_ch", "22,9,7")])),
        Step::api("itv", "get_fav_ids", json!(["22", "9", "7"])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    assert_eq!(
        portal.toggle_favorite(Kind::Live, "7").await.unwrap().len(),
        3
    );
    fixture.finish();
}

#[tokio::test]
async fn favorite_sync_yields_between_pages_writes_and_verification() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        ordered("vod", 2, 1, json!([{"id":"9","fav":1}])),
        Step::api("itv", "get_fav_ids", json!(["33"])),
        ordered("vod", 2, 1, json!([{"id":"10","fav":1}])).check(|r| r.query(&[("p", "2")])),
        Step::api("vod", "set_fav", json!(true)).check(|r| r.query(&[("video_id", "11")])),
        Step::api("vod", "del_fav", json!(true)).check(|r| r.query(&[("video_id", "10")])),
        ordered("vod", 2, 2, json!([{"id":"9","fav":1},{"id":"11","fav":1}])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    let mut sync = media_hub_providers::stalker::FavoriteSync::default();
    let desired = ["9".to_owned(), "11".to_owned()].into_iter().collect();
    assert!(sync
        .advance(&mut portal, Kind::Movie, &desired)
        .await
        .unwrap()
        .is_none());
    assert!(portal
        .favorite_ids(Kind::Live)
        .await
        .unwrap()
        .contains("33"));
    for _ in 0..3 {
        assert!(sync
            .advance(&mut portal, Kind::Movie, &desired)
            .await
            .unwrap()
            .is_none());
    }
    assert_eq!(
        sync.advance(&mut portal, Kind::Movie, &desired)
            .await
            .unwrap(),
        Some((desired, true))
    );
    fixture.finish();
}

#[tokio::test]
async fn movie_details_unwraps_single_object_array_and_marks_empty_unavailable() {
    let fixture = Fixture::start(vec![
        handshake("handshake"),
        profile("profile"),
        Step::api(
            "vod",
            "get_movie_details",
            json!([{"id":"7","name":"Movie","plot":"Wrapped"}]),
        )
        .check(|r| r.query(&[("movie_id", "7")])),
        Step::api("vod", "get_movie_details", json!([])).check(|r| r.query(&[("movie_id", "8")])),
        Step::api("vod", "get_movie_details", json!(false))
            .check(|r| r.query(&[("movie_id", "9")])),
    ]);
    let mut portal = fixture.portal(Device::Generic);
    assert_eq!(portal.movie_details("7").await.unwrap()["plot"], "Wrapped");
    assert!(matches!(
        portal.movie_details("8").await,
        Err(Error::Response("movie details unavailable"))
    ));
    assert!(matches!(
        portal.movie_details("9").await,
        Err(Error::Response("movie details unavailable"))
    ));
    fixture.finish();
}
