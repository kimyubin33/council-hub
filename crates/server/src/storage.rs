//! All storage addresses are server-generated. The browser only receives file IDs.
use async_trait::async_trait;
use axum::body::Bytes;
use object_store::{ObjectStore, aws::AmazonS3Builder, local::LocalFileSystem, path::Path};
use sqlx::PgPool;
use std::{env, sync::Arc, time::Duration};
use uuid::Uuid;

#[derive(Debug)]
pub struct StorageError;

#[async_trait]
pub trait Storage: Send + Sync {
    async fn put(&self, org: Uuid, id: Uuid, bytes: Bytes) -> Result<(), StorageError>;
    async fn get(&self, org: Uuid, id: Uuid, size: i64) -> Result<Bytes, StorageError>;
    async fn remove(&self, org: Uuid, id: Uuid) -> Result<(), StorageError>;
}

struct Objects(Box<dyn ObjectStore>);

fn key(org: Uuid, id: Uuid) -> Path {
    Path::from(format!("council/{org}/{id}"))
}

#[async_trait]
impl Storage for Objects {
    async fn put(&self, org: Uuid, id: Uuid, bytes: Bytes) -> Result<(), StorageError> {
        self.0
            .put(&key(org, id), bytes.into())
            .await
            .map_err(|_| StorageError)?;
        Ok(())
    }
    async fn get(&self, org: Uuid, id: Uuid, size: i64) -> Result<Bytes, StorageError> {
        let object = self.0.get(&key(org, id)).await.map_err(|_| StorageError)?;
        if object.meta.size != size as u64 {
            return Err(StorageError);
        }
        object.bytes().await.map_err(|_| StorageError)
    }
    async fn remove(&self, org: Uuid, id: Uuid) -> Result<(), StorageError> {
        match self.0.delete(&key(org, id)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(_) => Err(StorageError),
        }
    }
}

#[derive(Clone)]
pub struct FileStore {
    pub backend: Arc<dyn Storage>,
    pub max_bytes: i64,
    pub quota_bytes: i64,
    pub trash_days: i32,
}

const MB: i64 = 1024 * 1024;
impl FileStore {
    pub fn new(backend: Arc<dyn Storage>) -> Self {
        Self {
            backend,
            max_bytes: 100 * MB,
            quota_bytes: 10240 * MB,
            trash_days: 30,
        }
    }
    pub fn memory() -> Self {
        Self::new(Arc::new(Objects(Box::new(
            object_store::memory::InMemory::new(),
        ))))
    }
    pub fn local(dir: impl AsRef<std::path::Path>) -> Result<Self, &'static str> {
        std::fs::create_dir_all(&dir).map_err(|_| "파일 저장 폴더를 만들 수 없습니다.")?;
        let disk =
            LocalFileSystem::new_with_prefix(dir).map_err(|_| "파일 저장 경로를 확인하세요.")?;
        Ok(Self::new(Arc::new(Objects(Box::new(disk)))))
    }
    pub fn s3(
        endpoint: &str,
        bucket: &str,
        region: &str,
        access: &str,
        secret: &str,
    ) -> Result<Self, &'static str> {
        let local = endpoint
            .strip_prefix("http://127.0.0.1:")
            .is_some_and(|p| p.trim_end_matches('/').parse::<u16>().is_ok());
        if !local && !endpoint.starts_with("https://") {
            return Err("S3 주소에 HTTPS를 사용하세요.");
        }
        let remote = AmazonS3Builder::new()
            .with_endpoint(endpoint.trim_end_matches('/'))
            .with_allow_http(local)
            .with_bucket_name(bucket)
            .with_region(region)
            .with_virtual_hosted_style_request(false)
            .with_access_key_id(access)
            .with_secret_access_key(secret)
            .build()
            .map_err(|_| "S3 저장소 설정을 확인하세요.")?;
        Ok(Self::new(Arc::new(Objects(Box::new(remote)))))
    }
    pub fn from_env() -> Result<Self, &'static str> {
        let required = |name| {
            env::var(name)
                .ok()
                .filter(|s| !s.trim().is_empty())
                .ok_or("S3 연결 설정이 누락되었습니다.")
        };
        let number = |name, default, max| match env::var(name) {
            Err(env::VarError::NotPresent) => Ok(default),
            v => v
                .ok()
                .and_then(|n| n.parse::<i64>().ok())
                .filter(|n| (1..=max).contains(n))
                .ok_or("파일 용량과 휴지통 보관 기간 설정을 확인하세요."),
        };
        let mut store = match env::var("COUNCIL_FILE_BACKEND").as_deref() {
            Ok("local") | Err(env::VarError::NotPresent) => {
                Self::local(env::var_os("COUNCIL_FILE_DIR").unwrap_or_else(|| "data/files".into()))?
            }
            Ok("s3") => Self::s3(
                &required("COUNCIL_S3_ENDPOINT")?,
                &required("COUNCIL_S3_BUCKET")?,
                &required("COUNCIL_S3_REGION")?,
                &required("COUNCIL_S3_ACCESS_KEY_ID")?,
                &required("COUNCIL_S3_SECRET_ACCESS_KEY")?,
            )?,
            _ => return Err("COUNCIL_FILE_BACKEND는 local 또는 s3로 설정하세요."),
        };
        store.max_bytes = number("COUNCIL_FILE_MAX_MB", 100, 100)? * MB;
        store.quota_bytes = number("COUNCIL_FILE_QUOTA_MB", 10240, 1024 * 1024 * 1024)? * MB;
        store.trash_days = number("COUNCIL_FILE_TRASH_DAYS", 30, 3650)? as i32;
        Ok(store)
    }

    pub async fn sweep(&self, pool: &PgPool) -> Result<(), StorageError> {
        sqlx::query(
            "WITH expired AS (
            SELECT id FROM files WHERE expires_at<=clock_timestamp()
            ORDER BY expires_at LIMIT 50 FOR UPDATE SKIP LOCKED
        ), queued AS (
            INSERT INTO file_cleanup(object_id,org_id)
            SELECT v.id,v.org_id FROM file_versions v JOIN expired e ON e.id=v.file_id
            WHERE v.object_id=v.id ON CONFLICT DO NOTHING
        ) DELETE FROM files WHERE id IN (SELECT id FROM expired)",
        )
        .execute(pool)
        .await
        .map_err(|_| StorageError)?;
        let jobs: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT org_id,object_id FROM file_cleanup ORDER BY queued_at LIMIT 100",
        )
        .fetch_all(pool)
        .await
        .map_err(|_| StorageError)?;
        for (org, id) in jobs {
            tokio::time::timeout(Duration::from_secs(30), self.backend.remove(org, id))
                .await
                .map_err(|_| StorageError)??;
            sqlx::query("DELETE FROM file_cleanup WHERE org_id=$1 AND object_id=$2")
                .bind(org)
                .bind(id)
                .execute(pool)
                .await
                .map_err(|_| StorageError)?;
        }
        Ok(())
    }
}
