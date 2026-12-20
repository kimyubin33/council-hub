use super::*;
use server::storage::FileStore;

fn setup(f: &mut Fixture, quota: i64) -> FileStore {
    let mut store = FileStore::memory();
    store.max_bytes = 8;
    store.quota_bytes = quota;
    f.app = server::router_with_files(
        Some(f.pool.clone()),
        Some(TotpKey::from_hex(&"9f".repeat(32)).unwrap()),
        store.clone(),
    );
    store
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn room_file_retries_versions_quota_and_hash_validation() -> Result {
    let mut f = Fixture::council().await?;
    let store = setup(&mut f, 8);
    let lead = f.sign_in(PLANNING).await;
    let other = f.sign_in(PR).await;
    let room = f.room("기획부").await?;
    let root = format!("rooms/{room}/files");
    let folders = format!("rooms/{room}/folders");
    f.post(&folders, &lead, json!({"name":"../경로"}), 400)
        .await;
    let parent = f.post(&folders, &lead, json!({"name":"자료"}), 200).await;
    let body = json!({"name":"메모.txt","parent":parent["id"],"data":"YWJjZA=="});
    f.post(&root, &other, body.clone(), 403).await;
    let (one, two) = tokio::join!(
        f.change("POST", &root, &lead, body.clone(), "upload", 200),
        f.change("POST", &root, &lead, body.clone(), "upload", 200)
    );
    assert_eq!(one, two);
    let file = format!("files/{}", text(&one["id"]));
    let versions = format!("{file}/versions");
    let raw = format!("{versions}/{}", text(&one["version_id"]));
    f.get(&other, &raw, 403).await;
    f.get(&other, &versions, 403).await;
    f.change(
        "DELETE",
        &file,
        &other,
        json!({"revision":1}),
        "denied",
        403,
    )
    .await;
    assert_eq!(f.get(&lead, &raw, 200).await["data"], body["data"]);
    f.post(&root, &lead, body.clone(), 409).await;
    let mut new = body.clone();
    new["existing"] = one["id"].clone();
    new["revision"] = json!(1);
    new["data"] = json!("ZWZnaA==");
    let (a, b) = tokio::join!(
        f.send_with_key("POST", &root, &lead, new.clone(), Some("first")),
        f.send_with_key("POST", &root, &lead, new.clone(), Some("second"))
    );
    assert!(matches!((a.0, b.0), (200, 409) | (409, 200)));
    let third = f
        .post(
            &format!("{file}/restore"),
            &lead,
            json!({"revision":2,"version":one["version_id"]}),
            200,
        )
        .await;
    let history = f.get(&lead, &versions, 200).await;
    assert_eq!(history["versions"].as_array().unwrap().len(), 3);
    assert_eq!(history["versions"][0]["restored_from"], 1);
    let current = format!("{versions}/{}", text(&third["version_id"]));
    assert_eq!(f.get(&lead, &current, 200).await["data"], body["data"]);
    assert_eq!(f.get(&lead, &root, 200).await["used"], 8);
    f.post(&root, &lead, json!({"name":"공간.txt","data":"YQ=="}), 409)
        .await;
    f.post(
        &root,
        &lead,
        json!({"name":"크기.txt","data":"MTIzNDU2Nzg5"}),
        400,
    )
    .await;
    let org: Uuid = sqlx::query_scalar("SELECT org_id FROM files WHERE id=$1")
        .bind(text(&one["id"]).parse::<Uuid>()?)
        .fetch_one(&f.pool)
        .await?;
    assert!(
        store
            .backend
            .put(
                org,
                text(&one["version_id"]).parse()?,
                axum::body::Bytes::from_static(b"oops")
            )
            .await
            .is_ok()
    );
    f.get(&lead, &current, 409).await;
    f.post(
        &format!("{file}/restore"),
        &lead,
        json!({"revision":3,"version":one["version_id"]}),
        409,
    )
    .await;
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn trash_restore_name_collision_and_expiration_remove_objects() -> Result {
    let mut f = Fixture::council().await?;
    let store = setup(&mut f, 16);
    let lead = f.sign_in(PLANNING).await;
    let room = f.room("기획부").await?;
    let root = format!("rooms/{room}/files");
    let parent = f
        .post(
            &format!("rooms/{room}/folders"),
            &lead,
            json!({"name":"폴더"}),
            200,
        )
        .await;
    let dir = format!("files/{}", text(&parent["id"]));
    let body = json!({"name":"연습.txt","parent":parent["id"],"data":"YWJjZA=="});
    let a = f.post(&root, &lead, body.clone(), 200).await;
    let path = format!("files/{}", text(&a["id"]));
    let restore = format!("{path}/restore");
    let raw = format!("{path}/versions/{}", text(&a["version_id"]));
    f.change(
        "DELETE",
        &dir,
        &lead,
        json!({"revision":1}),
        "nonempty",
        409,
    )
    .await;
    f.change("DELETE", &path, &lead, json!({"revision":1}), "delete", 200)
        .await;
    f.get(&lead, &raw, 404).await;
    assert_eq!(f.get(&lead, &root, 200).await["trash"][0]["id"], a["id"]);
    assert!(store.sweep(&f.pool).await.is_ok());
    f.post(&restore, &lead, json!({"revision":2}), 200).await;
    f.get(&lead, &raw, 200).await;
    f.change("DELETE", &path, &lead, json!({"revision":3}), "again", 200)
        .await;
    f.post(&root, &lead, body, 200).await;
    f.post(&restore, &lead, json!({"revision":4}), 409).await;
    let org:Uuid=sqlx::query_scalar("UPDATE files SET deleted_at=now()-interval '31 days',expires_at=now()-interval '1 day' WHERE id=$1 RETURNING org_id")
        .bind(text(&a["id"]).parse::<Uuid>()?).fetch_one(&f.pool).await?;
    f.post(&restore, &lead, json!({"revision":4}), 404).await;
    assert!(store.sweep(&f.pool).await.is_ok());
    assert!(
        store
            .backend
            .get(org, text(&a["version_id"]).parse()?, 4)
            .await
            .is_err()
    );
    f.get(&lead, &path, 404).await;
    assert_eq!(f.get(&lead, &root, 200).await["used"], 4);
    f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn published_expense_link_pins_original_without_granting_room_access() -> Result {
    let c = Case::new().await?;
    let f = &c.f;
    let room = f.room("기획부").await?;
    let root = format!("rooms/{room}/files");
    let item = f
        .post(
            &root,
            &c.lead,
            json!({"name":"자료.txt","data":"YWJjZA=="}),
            200,
        )
        .await;
    let doc = f.post(&c.path, &c.lead, c.request(), 200).await;
    let path = format!("files/{}", text(&item["id"]));
    let ver = &doc["target"]["version"];
    f.post(
        &format!("{path}/links"),
        &c.lead,
        json!({"revision":1,"version":item["version_id"],"document":ver}),
        200,
    )
    .await;
    f.post(
        &root,
        &c.lead,
        json!({"name":"자료.txt","data":"YQ==","existing":item["id"],"revision":2}),
        200,
    )
    .await;
    let detail = f.get(&c.chair, &path, 200).await;
    assert_eq!(detail["protected"], true);
    assert_eq!(detail["links"][0]["expense"], doc["expense_id"]);
    assert_eq!(
        detail["links"][0]["digest"],
        detail["versions"][1]["digest"]
    );
    f.change(
        "DELETE",
        &path,
        &c.lead,
        json!({"revision":3}),
        "trash",
        409,
    )
    .await;
    assert!(
        sqlx::query("UPDATE files SET deleted_at=now(),expires_at=now() WHERE id=$1")
            .bind(text(&item["id"]).parse::<Uuid>()?)
            .execute(&f.pool)
            .await
            .is_err()
    );
    f.get(&c.other, &format!("records/{}", text(ver)), 200)
        .await;
    f.get(&c.other, &path, 403).await;
    c.f.finish().await
}

#[tokio::test]
#[ignore = "requires disposable TEST_DATABASE_URL"]
async fn read_only_chair_and_storage_outage_do_not_publish_partial_files() -> Result {
    let mut f = Fixture::council().await?;
    let chair = f.sign_in(CHAIR).await;
    let cash = f.sign_in(TREASURER).await;
    let room = f.room("회계실").await?;
    let root = format!("rooms/{room}/files");
    let body = json!({"name":"안내.txt","data":"YWJjZA=="});
    assert_eq!(f.get(&chair, &root, 200).await["edit"], false);
    f.post(&root, &chair, body.clone(), 403).await;
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", tcp.local_addr()?);
    let app = axum::Router::new().fallback(|| async { axum::http::StatusCode::FORBIDDEN });
    let task = tokio::spawn(async move { axum::serve(tcp, app).await });
    let broken = FileStore::s3(&url, "private", "test", "example", "fixture")?;
    f.app = server::router_with_files(
        Some(f.pool.clone()),
        Some(TotpKey::from_hex(&"9f".repeat(32))?),
        broken,
    );
    f.change("POST", &root, &cash, body.clone(), "safe-upload", 503)
        .await;
    task.abort();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM file_versions")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM audit_log WHERE action='FILE_UPLOADED'")
            .fetch_one(&f.pool)
            .await?,
        0
    );
    setup(&mut f, 16);
    let saved = f
        .change("POST", &root, &cash, body, "safe-upload", 200)
        .await;
    let path = format!("files/{}", text(&saved["id"]));
    f.get(
        &chair,
        &format!("{path}/versions/{}", text(&saved["version_id"])),
        200,
    )
    .await;
    f.change(
        "DELETE",
        &path,
        &chair,
        json!({"revision":1}),
        "forbidden",
        403,
    )
    .await;
    f.finish().await
}
