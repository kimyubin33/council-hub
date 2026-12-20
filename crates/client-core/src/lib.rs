//! One encrypted, private SQLite database per verified desktop session and term.
//! Queries, URLs and credentials never enter SQLite. Only the native caller
//! knows which validated GET an opaque slot represents.
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde_json::Value;
use sqlx::{ConnectOptions, Connection, SqliteConnection, sqlite::SqliteConnectOptions};

const MAX_PAGE: usize = 2 * 1024 * 1024;
const MAX_BYTES: i64 = 24 * 1024 * 1024;
const MAX_PAGES: i64 = 96;
const MAX_DRAFTS: i64 = 20;

#[derive(Debug)]
pub enum Error {
    Database,
    Encryption,
    Limit,
    Invalid,
}
type Result<T> = std::result::Result<T, Error>;
impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Database
    }
}

pub struct Cache {
    db: SqliteConnection,
    key: LessSafeKey,
    counter: u64,
}
impl Cache {
    pub async fn open() -> Result<Self> {
        // SQLite opens an unnamed temporary database. SQLite owns its lifetime
        // and removes the file on close, including when a term is switched.
        let mut db = SqliteConnectOptions::new()
            .filename("")
            .create_if_missing(true)
            .pragma("secure_delete", "ON")
            .connect()
            .await?;
        sqlx::query(
            "CREATE TABLE snapshots (
            draft INTEGER NOT NULL, slot TEXT NOT NULL, seq INTEGER NOT NULL,
            stamp INTEGER NOT NULL, sealed BLOB NOT NULL, PRIMARY KEY(draft,slot))",
        )
        .execute(&mut db)
        .await?;
        let mut key = [0; 32];
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| Error::Encryption)?;
        let key =
            LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).map_err(|_| Error::Encryption)?);
        Ok(Self {
            db,
            key,
            counter: 0,
        })
    }
    fn nonce(seq: u64) -> Nonce {
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&seq.to_be_bytes());
        Nonce::assume_unique_for_key(nonce)
    }
    async fn put(&mut self, draft: bool, slot: &str, stamp: i64, bytes: &[u8]) -> Result<()> {
        self.counter = self.counter.checked_add(1).ok_or(Error::Limit)?;
        let seq = i64::try_from(self.counter).map_err(|_| Error::Limit)?;
        let mut sealed = bytes.to_vec();
        let aad = format!("{draft}/{slot}/{stamp}");
        self.key
            .seal_in_place_append_tag(
                Self::nonce(self.counter),
                Aad::from(aad.as_bytes()),
                &mut sealed,
            )
            .map_err(|_| Error::Encryption)?;
        let mut tx = self.db.begin().await?;
        sqlx::query("INSERT INTO snapshots(draft,slot,seq,stamp,sealed) VALUES(?,?,?,?,?)
            ON CONFLICT(draft,slot) DO UPDATE SET seq=excluded.seq,stamp=excluded.stamp,sealed=excluded.sealed")
            .bind(draft).bind(slot).bind(seq).bind(stamp).bind(sealed).execute(&mut *tx).await?;
        if draft {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM snapshots WHERE draft=1")
                .fetch_one(&mut *tx)
                .await?;
            if count > MAX_DRAFTS {
                return Err(Error::Limit);
            }
        } else {
            sqlx::query(
                "DELETE FROM snapshots WHERE draft=0 AND seq IN (
                SELECT seq FROM (SELECT seq,row_number() OVER(ORDER BY seq DESC) AS n,
                  sum(length(sealed)) OVER(ORDER BY seq DESC) AS bytes FROM snapshots WHERE draft=0)
                WHERE n>? OR bytes>?)",
            )
            .bind(MAX_PAGES)
            .bind(MAX_BYTES)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    async fn get(&mut self, draft: bool, slot: &str) -> Result<Option<(i64, Vec<u8>)>> {
        let row: Option<(i64, i64, Vec<u8>)> =
            sqlx::query_as("SELECT seq,stamp,sealed FROM snapshots WHERE draft=? AND slot=?")
                .bind(draft)
                .bind(slot)
                .fetch_optional(&mut self.db)
                .await?;
        let Some((seq, stamp, mut sealed)) = row else {
            return Ok(None);
        };
        let aad = format!("{draft}/{slot}/{stamp}");
        let len = self
            .key
            .open_in_place(
                Self::nonce(seq as u64),
                Aad::from(aad.as_bytes()),
                &mut sealed,
            )
            .map_err(|_| Error::Encryption)?
            .len();
        sealed.truncate(len);
        Ok(Some((stamp, sealed)))
    }
    pub async fn store(&mut self, slot: u64, stamp: i64, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_PAGE || serde_json::from_slice::<Value>(bytes).is_err() {
            return Err(Error::Invalid);
        }
        self.put(false, &slot.to_string(), stamp, bytes).await
    }
    pub async fn read(&mut self, slot: u64) -> Result<Option<(i64, Vec<u8>)>> {
        self.get(false, &slot.to_string()).await
    }
    pub async fn remove(&mut self, slot: u64) -> Result<()> {
        sqlx::query("DELETE FROM snapshots WHERE draft=0 AND slot=?")
            .bind(slot.to_string())
            .execute(&mut self.db)
            .await?;
        Ok(())
    }
    pub async fn clear_pages(&mut self) -> Result<()> {
        sqlx::query("DELETE FROM snapshots WHERE draft=0")
            .execute(&mut self.db)
            .await?;
        Ok(())
    }
    pub async fn save_draft(&mut self, id: &str, stamp: i64, value: &Value) -> Result<()> {
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) || !value.is_object() {
            return Err(Error::Invalid);
        }
        let bytes = serde_json::to_vec(value).map_err(|_| Error::Invalid)?;
        if bytes.len() > 256 * 1024 {
            return Err(Error::Limit);
        }
        self.put(true, id, stamp, &bytes).await
    }
    pub async fn drafts(&mut self) -> Result<Vec<Value>> {
        let keys: Vec<String> =
            sqlx::query_scalar("SELECT slot FROM snapshots WHERE draft=1 ORDER BY seq DESC")
                .fetch_all(&mut self.db)
                .await?;
        let mut items = Vec::new();
        for id in keys {
            let (at, bytes) = self.get(true, &id).await?.ok_or(Error::Invalid)?;
            let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
            v["local_id"] = Value::String(id);
            v["saved_at"] = Value::from(at);
            items.push(v);
        }
        Ok(items)
    }
    pub async fn delete_draft(&mut self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM snapshots WHERE draft=1 AND slot=?")
            .bind(id)
            .execute(&mut self.db)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn private_sqlite_snapshots_and_integrity() -> Result<()> {
        let mut c = Cache::open().await?;
        let page = br#"{"title":"unpublished-example"}"#;
        c.store(7, 101, page).await?;
        assert_eq!(c.read(7).await?, Some((101, page.to_vec())));
        let raw: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM snapshots")
            .fetch_one(&mut c.db)
            .await?;
        assert!(!raw.windows(11).any(|s| s == b"unpublished"));
        assert!(Cache::open().await?.read(7).await?.is_none());
        sqlx::query("UPDATE snapshots SET stamp=100")
            .execute(&mut c.db)
            .await?;
        assert!(matches!(c.read(7).await, Err(Error::Encryption)));
        Ok(())
    }
    #[tokio::test]
    async fn bounded_reads_do_not_evict_drafts() -> Result<()> {
        let mut c = Cache::open().await?;
        let id = "a".repeat(32);
        c.save_draft(&id, 1, &json!({"title":"작성"})).await?;
        for n in 1..=97 {
            c.store(n, 2, b"{}").await?;
        }
        assert!(c.read(1).await?.is_none());
        assert!(c.read(97).await?.is_some());
        c.clear_pages().await?;
        assert!(c.read(97).await?.is_none());
        assert_eq!(c.drafts().await?[0]["title"], "작성");
        c.delete_draft(&id).await?;
        assert!(c.drafts().await?.is_empty());
        assert!(c.store(1, 2, b"not json").await.is_err());
        Ok(())
    }
    #[tokio::test]
    async fn draft_limit_preserves_all_existing_edits() -> Result<()> {
        let mut c = Cache::open().await?;
        for n in 0..MAX_DRAFTS {
            c.save_draft(&format!("{n:032x}"), n, &json!({"revision":n}))
                .await?;
        }
        assert!(matches!(
            c.save_draft(&"b".repeat(32), 2, &json!({})).await,
            Err(Error::Limit)
        ));
        c.save_draft(&"0".repeat(32), 33, &json!({"title":"최신"}))
            .await?;
        let all = c.drafts().await?;
        assert_eq!(all.len(), MAX_DRAFTS as usize);
        assert_eq!(all[0]["title"], "최신");
        Ok(())
    }
}
