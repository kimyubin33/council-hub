//! Request identity and the small response saved in the business transaction.
use super::{Actor, AuthResult, CONFLICT, Command, INTERNAL, Value};
use ring::digest::{Context, SHA256};
use std::io::{self, Write};

// Stream the JSON into the digest. A request with a quote or receipt can be
// 140 MiB, so building another full string for every retry is expensive.
struct DigestWriter(Context);

impl Write for DigestWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(in crate::auth::workspace) struct Submission {
    key: String,
    digest: Vec<u8>,
}

impl Submission {
    pub(super) fn new(key: String, cmd: Command, path: &str, body: &Value) -> AuthResult<Self> {
        Self::with_tag(key, &format!("{cmd:?}"), path, body)
    }
    pub fn with_tag(key: String, tag: &str, path: &str, body: &Value) -> AuthResult<Self> {
        // Preserve the bytes used by receipts since migration 0004.
        let mut writer = DigestWriter(Context::new(&SHA256));
        writer.0.update(format!("{tag} {path} ").as_bytes());
        serde_json::to_writer(&mut writer, body).map_err(|_| INTERNAL)?;
        Ok(Self {
            key,
            digest: writer.0.finish().as_ref().to_vec(),
        })
    }

    // Separate statement after the term lock, so a waiter sees the committed
    // result of its predecessor. Authorization is still checked on every call.
    pub async fn previous(&self, actor: &mut Actor) -> AuthResult<Option<Value>> {
        let saved: Option<(Vec<u8>, Value)> = sqlx::query_as(
            "SELECT digest,receipt FROM approval_requests
             WHERE org_id=$1 AND term_id=$2 AND created_by=$3 AND request_key=$4",
        )
        .bind(actor.org())
        .bind(actor.term())
        .bind(actor.user())
        .bind(&self.key)
        .fetch_optional(&mut *actor.tx)
        .await?;
        match saved {
            Some((digest, receipt)) if digest == self.digest => Ok(Some(receipt)),
            Some(_) => Err(CONFLICT),
            None => Ok(None),
        }
    }

    pub async fn save(self, actor: &mut Actor, receipt: &Value) -> AuthResult<()> {
        sqlx::query(
            "INSERT INTO approval_requests(org_id,term_id,created_by,request_key,digest,receipt)
             VALUES($1,$2,$3,$4,$5,$6)",
        )
        .bind(actor.org())
        .bind(actor.term())
        .bind(actor.user())
        .bind(self.key)
        .bind(self.digest)
        .bind(receipt)
        .execute(&mut *actor.tx)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{crypto, workspace::approval::receipts::Action};
    use serde_json::json;

    #[test]
    fn stored_expense_and_attachment_keys_remain_replayable() -> AuthResult<()> {
        let body =
            json!({"title":"행사 \"준비\"\n", "file":{"data":"JVBERi0xLjQK"}, "items":[1,2]});
        for (cmd, tag, path) in [
            (Command::SubmitExpense, "SubmitExpense", "/api/v1/expenses"),
            (
                Command::Evidence(Action::Upload),
                "Evidence(Upload)",
                "/api/v1/expenses/1/receipts",
            ),
            (
                Command::Evidence(Action::Finalize),
                "Evidence(Finalize)",
                "/api/v1/expenses/1/finalize",
            ),
        ] {
            let saved = crypto::fingerprint(&format!("{tag} {path} {body}"));
            assert_eq!(Submission::new("k".into(), cmd, path, &body)?.digest, saved);
        }
        Ok(())
    }
}
