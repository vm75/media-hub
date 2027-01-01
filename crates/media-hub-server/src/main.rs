mod api;
mod archive;
mod artwork;
mod browser;
mod browser_media;
mod catalog_jobs;
mod channel_logos;
mod config;
mod local_library;
mod login;
mod media;
mod parental;
mod portals;
mod remote;
mod scheduler;
mod sessions;
mod state;
mod transfers;
mod youtube;

fn main() {
    // Read the project .env before Tokio starts worker threads. Explicit
    // process variables win; a missing file is normal in a container.
    let result = load_environment().and_then(|()| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|_| "Cannot initialize server runtime".to_string())?
            .block_on(run())
    });
    if let Err(error) = result {
        eprintln!("media-hub-server: {error}");
        std::process::exit(1);
    }
}

fn load_environment() -> Result<(), String> {
    match dotenvy::dotenv() {
        Ok(_) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        // The parser's error may contain a secret value. Never print it.
        Err(_) => Err("Cannot load .env; check permissions and syntax".into()),
    }
}

async fn run() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("Usage: media-hub-server CONFIG.json")?;
    if path == "--hash-password" {
        use std::io::Read;
        let mut password = String::new();
        std::io::stdin()
            .take(259)
            .read_to_string(&mut password)
            .map_err(|_| "Cannot read password")?;
        if password.ends_with('\n') {
            password.pop();
            if password.ends_with('\r') {
                password.pop();
            }
        }
        println!("{}", login::hash_password(&password)?);
        return Ok(());
    }
    if path == "--library-admin" {
        let args=std::env::args().skip(2).collect::<Vec<_>>();
        let [file,account,client,action]=args.as_slice() else {return Err("Usage: --library-admin CONFIG ACCOUNT CLIENT grant|revoke".into())};
        let config=config::Config::load(std::path::Path::new(file))?;
        if !config.clients.iter().any(|c|&c.account==account && &c.id==client){return Err("Unknown account or client".into())}
        let level=match action.as_str(){"grant"=>3,"revoke"=>0,_=>return Err("Expected grant or revoke".into())};
        return media_hub_library::Library::open(&config.database).and_then(|db|db.set_local_access(account,client,level)).map_err(|_|"Cannot save library access".into());
    }
    if path == "--remote-admin" {
        let config_path = std::env::args_os()
            .nth(2)
            .ok_or("Usage: media-hub-server --remote-admin CONFIG.json")?;
        return remote::operator::run(std::path::Path::new(&config_path));
    }
    let config = config::Config::load(std::path::Path::new(&path))?;
    // The development launcher owns the browser port and proxies API requests.
    let dev_api = std::env::args_os()
        .nth(2)
        .is_some_and(|arg| arg == "--dev-api");
    let listen = config.listen;
    let address = if dev_api {
        ([127, 0, 0, 1], 0).into()
    } else {
        listen
    };
    let browser = if dev_api {
        None
    } else {
        config.web_ui.as_deref().map(browser::routes).transpose()?
    };
    let startup = media_hub_core::diagnostics::Span::new("server.startup");
    let logo_index = config.database.with_extension("channel-logos.json");
    // Bulk archive probing is opt-in. Normal browsing refreshes only the selected guide.
    let archive_time = if std::env::var_os("MEDIA_HUB_CATCHUP_REFRESH_TIME").is_some() {
        Some(archive::refresh_time()?)
    } else {
        None
    };
    let app = state::App::new(config)?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|error| format!("Cannot bind listener at {address}: {error}"))?;
    let shutdown = app.shutdown.clone();
    let logos_task = tokio::spawn(channel_logos::maintain(app.clone(), logo_index));
    let youtube_task = tokio::spawn(youtube::maintain(app.clone()));
    let reaper = tokio::spawn(sessions::reap(app.clone()));
    crate::local_library::prune_and_startup_scan(&app).await;
    for grant in app.default_grants() {
        if app.transfers.contains_key(&grant.account) {
            tokio::spawn(transfers::maintain(app.clone(), grant.clone()));
        }
        tokio::spawn(api::maintain_catalog(app.clone(), grant.clone()));
        if let Some(time) = archive_time.as_ref() {
            tokio::spawn(archive::maintain(app.clone(), grant.clone(), time.clone()));
        }
        tokio::spawn(media::maintain_favorites(app.clone(), grant));
    }
    drop(startup);
    eprintln!(
        "media-hub-server ready (youtube: {}, downloads: {}, performance trace: {})",
        if app.youtube.is_configured() {
            "configured"
        } else {
            "not configured"
        },
        if app.transfers.is_empty() {
            "disabled"
        } else {
            "enabled"
        },
        if media_hub_core::diagnostics::enabled() {
            "enabled"
        } else {
            "disabled"
        }
    );
    if dev_api {
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        // Share only the routing settings with Vite, never the private config or dotenv.
        let origin = std::env::var("MEDIA_HUB_DEV_ORIGIN")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                app.remote
                    .settings
                    .host
                    .as_ref()
                    .map(|host| format!("https://{host}"))
            });
        println!(
            "{}",
            serde_json::json!({
                "target": format!("http://{addr}"),
                "host": listen.ip(),
                "port": listen.port(),
                "origin": origin,
            })
        );
    }
    let mut router = api::router(app.clone());
    if let Some(browser) = browser {
        router = router.merge(browser);
    }
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            shutdown.send_replace(true);
        })
        .await;
    app.shutdown.send_replace(true);
    let _ = reaper.await;
    let _ = logos_task.await;
    let _ = youtube_task.await;
    app.stop().await;
    result.map_err(|_| "HTTP server failed".into())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate.recv() => {} }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests;
