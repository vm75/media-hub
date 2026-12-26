use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use std::path::{Path as FsPath, PathBuf};

pub fn routes(directory: &FsPath) -> Result<Router, String> {
    if !directory.join("index.html").is_file() {
        return Err("web_ui must point to a built browser application".into());
    }
    Ok(Router::new()
        .route("/", get(index))
        .route("/assets/{file}", get(asset))
        .with_state(directory.to_owned()))
}

async fn index(State(directory): State<PathBuf>) -> Response {
    serve(
        directory.join("index.html"),
        "text/html; charset=utf-8",
        "no-cache",
    )
    .await
}

async fn asset(State(directory): State<PathBuf>, Path(file): Path<String>) -> Response {
    // Serve only flat filenames emitted by Vite. The build directory is operator-owned.
    if !file
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let media_type = match file.rsplit_once('.').map(|(_, extension)| extension) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("ttf") => "font/ttf",
        Some("png") => "image/png",
        Some("wasm") => "application/wasm",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    serve(
        directory.join("assets").join(file),
        media_type,
        "public, max-age=31536000, immutable",
    )
    .await
}

async fn serve(path: PathBuf, media_type: &'static str, cache: &'static str) -> Response {
    // Workers enforce the policy on their own script response. Only the
    // compatibility worker needs to compile a same-origin WebAssembly module.
    let worker = path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.starts_with("live-compat.worker-") && s.ends_with(".js"));
    match tokio::fs::read(path).await {
        Ok(bytes) => ([
            (header::CONTENT_TYPE, media_type),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONTENT_SECURITY_POLICY, if worker {
                "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'"
            } else { "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' https: blob: data:; media-src 'self' https: blob:; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'" }),
        ], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::routes;
    use axum::{
        body::{to_bytes, Body},
        http::{header, Request, StatusCode},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn serves_browser_assets_with_scoped_worker_policy() {
        let dir =
            std::env::temp_dir().join(format!("media-hub-browser-test-{}", std::process::id()));
        let assets = dir.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(dir.join("index.html"), b"<html></html>").unwrap();
        std::fs::write(assets.join("logo-123.png"), b"\x89PNG").unwrap();
        std::fs::write(assets.join("decoder-123.wasm"), b"wasm").unwrap();
        std::fs::write(assets.join("live-compat.worker-123.js"), b"worker").unwrap();
        let router = routes(&dir).unwrap();
        for (path, worker) in [
            ("/", false),
            ("/assets/live-compat.worker-123.js", true),
            ("/assets/decoder-123.wasm", false),
        ] {
            let response = router
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap();
            assert_eq!(policy.contains("'wasm-unsafe-eval'"), worker);
            if path.ends_with(".wasm") {
                assert_eq!(response.headers()[header::CONTENT_TYPE], "application/wasm");
            }
        }
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/assets/logo-123.png")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/png"
        );
        assert_eq!(
            to_bytes(response.into_body(), 64).await.unwrap().as_ref(),
            b"\x89PNG"
        );
        let missing = router
            .oneshot(
                Request::builder()
                    .uri("/assets/logo-123.svg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
