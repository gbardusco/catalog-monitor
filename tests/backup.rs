use axum::{body::Body, http::Request};
use catalog_monitor::{api, app::App, db};
use tower::ServiceExt;

async fn call(app: &std::sync::Arc<App>, req: Request<Body>) -> (u16, Vec<u8>) {
    let resp = api::router(app.clone()).oneshot(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, bytes.to_vec())
}

#[tokio::test]
async fn backup_pela_api_restaura_em_outra_instancia() {
    let a = App::new(db::open_memory().unwrap(), "http://127.0.0.1:9", 0);
    db::add_composer(&mut a.db.lock().unwrap(), "Dua Lipa", &[]).unwrap();
    let (status, data) = call(
        &a,
        Request::get("/api/backup")
            .header("host", "localhost")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    assert!(data.starts_with(b"SQLite format 3\0"));

    // arquivo grande (> limite padrão de 2 MB do axum) também é aceito
    let b = App::new(db::open_memory().unwrap(), "http://127.0.0.1:9", 0);
    {
        let c = b.db.lock().unwrap();
        c.execute(
            "INSERT INTO settings(key,value) VALUES ('pad', ?)",
            ["x".repeat(3 * 1024 * 1024)],
        )
        .unwrap();
    }
    let (_, big) = call(
        &b,
        Request::get("/api/backup")
            .header("host", "localhost")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(big.len() > 3 * 1024 * 1024);
    let c = App::new(db::open_memory().unwrap(), "http://127.0.0.1:9", 0);
    let (status, _) = call(
        &c,
        Request::post("/api/restore")
            .header("host", "localhost")
            .header("origin", "http://localhost:8787")
            .body(Body::from(big))
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);

    // restaura o backup de `a` em `b`
    let (status, _) = call(
        &b,
        Request::post("/api/restore")
            .header("host", "localhost")
            .header("origin", "http://localhost:8787")
            .body(Body::from(data.clone()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, 200);
    let name: String =
        b.db.lock()
            .unwrap()
            .query_row("SELECT name FROM composers", [], |r| r.get(0))
            .unwrap();
    assert_eq!(name, "Dua Lipa");

    // arquivo inválido
    let (status, body) = call(
        &b,
        Request::post("/api/restore")
            .header("host", "localhost")
            .body(Body::from("nada"))
            .unwrap(),
    )
    .await;
    assert_eq!((status, body.as_slice()), (400, &b"err.invalid_backup"[..]));

    // outra origem (CSRF) é recusada
    let (status, _) = call(
        &b,
        Request::post("/api/restore")
            .header("host", "localhost")
            .header("origin", "https://evil.example")
            .body(Body::from(data))
            .unwrap(),
    )
    .await;
    assert_eq!(status, 403);
}
