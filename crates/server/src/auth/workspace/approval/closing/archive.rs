use super::*;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

struct Bundle {
    zip: ZipWriter<Cursor<Vec<u8>>>,
    manifest: String,
}
impl Bundle {
    fn add(&mut self, name: &str, data: &[u8]) -> AuthResult<()> {
        self.manifest += &format!("{}  {name}\n", hash(data));
        self.zip
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|_| INTERNAL)?;
        self.zip.write_all(data).map_err(|_| INTERNAL)
    }
    fn finish(mut self) -> AuthResult<Vec<u8>> {
        let manifest = std::mem::take(&mut self.manifest);
        self.add("SHA256SUMS.txt", manifest.as_bytes())?;
        Ok(self.zip.finish().map_err(|_| INTERNAL)?.into_inner())
    }
}
fn csv_text(s: &str) -> String {
    let protect =
        if s.trim_start().starts_with(['+', '-', '=', '@']) || s.starts_with(['\t', '\r', '\n']) {
            "'"
        } else {
            ""
        };
    format!("\"{protect}{}\"", s.replace('"', "\"\""))
}
fn ledger_files(rows: &[JournalRecord]) -> AuthResult<(String, Vec<u8>)> {
    let mut csv = String::from(
        "\u{feff}순번,전표일,적요,전표 ID,원전표 ID,계정 ID,예산 항목 ID,차변,대변,이전 해시,해시\r\n",
    );
    let mut json = Vec::new();
    for r in rows {
        let prev = HEXLOWER.encode(&r.prev_hash);
        let current = HEXLOWER.encode(&r.hash);
        for l in &r.lines {
            csv += &format!(
                "{},{},{},{},{},{},{},{},{},{},{}\r\n",
                r.seq,
                r.entry_date,
                csv_text(&r.description),
                r.id,
                r.reverses_entry_id
                    .map(|x| x.to_string())
                    .unwrap_or_default(),
                l.account_id,
                l.budget_line_id.map(|x| x.to_string()).unwrap_or_default(),
                l.debit.won(),
                l.credit.won(),
                prev,
                current
            );
        }
        json.extend(r.canonical_json().map_err(|_| INTERNAL)?);
        json.push(b'\n');
    }
    Ok((csv, json))
}
#[derive(sqlx::FromRow)]
struct Paper {
    id: Uuid,
    title: String,
    body: String,
    signatures: String,
}
#[derive(sqlx::FromRow)]
struct Proof {
    number: String,
    original: Vec<u8>,
    digest: Vec<u8>,
}

pub(super) async fn build(
    a: &mut Actor,
    version: Uuid,
    rows: &[JournalRecord],
    report: Report,
    snapshot: &Value,
) -> AuthResult<Vec<u8>> {
    let (org, term) = (a.org(), a.term());
    let start = planned_date(&report.from).ok_or(INTERNAL)?;
    let end = planned_date(&report.to).ok_or(INTERNAL)?;
    let related:Vec<Uuid>=sqlx::query_scalar("SELECT DISTINCT x.id FROM expense_requests x
        JOIN journal_entries e ON e.expense_id=x.id JOIN settlement_state s ON s.expense_id=x.id
        WHERE x.org_id=$1 AND x.term_id=$2 AND (e.entry_date BETWEEN $3 AND $4 OR EXISTS(
            SELECT FROM receipts r WHERE r.id=ANY(s.receipt_ids) AND r.spent_on BETWEEN $3 AND $4))")
        .bind(org).bind(term).bind(start).bind(end).fetch_all(&mut *a.tx).await?;
    let originals:Vec<Proof>=sqlx::query_as("SELECT r.number,r.original,r.digest FROM receipts r JOIN settlement_state s ON r.id=ANY(s.receipt_ids)
        WHERE r.org_id=$1 AND r.term_id=$2 AND r.expense_id=ANY($3) AND s.status='Posted' ORDER BY r.number")
        .bind(org).bind(term).bind(&related).fetch_all(&mut *a.tx).await?;
    let papers:Vec<Paper>=sqlx::query_as("WITH linked AS (
        SELECT $3::uuid AS id
        UNION SELECT version_id FROM ledger_starts WHERE org_id=$1 AND term_id=$2
        UNION SELECT version_id FROM expense_requests WHERE id=ANY($4)
        UNION SELECT supplement FROM settlement_state WHERE expense_id=ANY($4)
        UNION SELECT l.version_id FROM receipt_losses l JOIN settlement_state s ON l.receipt_id=ANY(s.receipt_ids)
            WHERE s.expense_id=ANY($4)
        UNION SELECT version_id FROM budgets WHERE org_id=$1 AND term_id=$2)
        SELECT v.id,v.title,v.body,string_agg(
            (CASE WHEN p.kind='President' THEN '학회장' ELSE '부학회장' END)
            || (CASE WHEN p.delegation_id IS NULL THEN ' ' ELSE ' 대행 ' END) || u.name
            || '   ·   승인   ' || to_char(p.decided_at AT TIME ZONE 'Asia/Seoul','YYYY-MM-DD HH24:MI'),E'\n' ORDER BY p.position) AS signatures
        FROM linked x JOIN document_versions v ON v.id=x.id JOIN evidence_decisions e ON e.id=v.id AND e.status='Approved'
        JOIN approval_steps p ON p.version_id=v.id AND p.round=1 AND p.decision='Approved'
        JOIN users u ON u.id=p.reviewer WHERE v.org_id=$1 AND v.term_id=$2 GROUP BY v.id ORDER BY v.id")
        .bind(org).bind(term).bind(version).bind(related).fetch_all(&mut *a.tx).await?;
    if !papers.iter().any(|p| p.id == version) {
        return Err(INTERNAL);
    }
    let chart: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'code',code,'name',name,'kind',kind)
        FROM accounts WHERE org_id=$1 ORDER BY code",
    )
    .bind(org)
    .fetch_all(&mut *a.tx)
    .await?;
    let (ledger, canonical) = ledger_files(rows)?;
    let seal = serde_json::to_vec_pretty(
        &json!({"closing_version":version,"snapshot":snapshot,"accounts":chart}),
    )
    .map_err(|_| INTERNAL)?;
    tokio::task::spawn_blocking(move || {
        let mut b = Bundle {
            zip: ZipWriter::new(Cursor::new(Vec::new())),
            manifest: String::new(),
        };
        b.add("ledger.csv", ledger.as_bytes())?;
        b.add("ledger.ndjson", &canonical)?;
        b.add("seal.json", &seal)?;
        b.add("settlement.pdf", &output::pdf(&report, false)?)?;
        b.add("settlement.xlsx", &output::xlsx(&report)?)?;
        b.add("public-summary.pdf", &output::pdf(&report, true)?)?;
        for p in papers {
            b.add(
                &format!("approvals/{}.pdf", p.id),
                &output::approval(&p.title, &p.body, &p.signatures)?,
            )?;
            b.add(
                &format!("approvals/{}.txt", p.id),
                format!("{}\n{}\n\n{}", p.title, p.signatures, p.body).as_bytes(),
            )?;
        }
        for r in originals {
            if digest(&SHA256, &r.original).as_ref() != r.digest
                || !r.number.bytes().all(|c| c.is_ascii_digit() || c == b'-')
            {
                return Err(CONFLICT);
            }
            let ext = if r.original.starts_with(b"%PDF-") {
                "pdf"
            } else if r.original.starts_with(b"\x89PNG") {
                "png"
            } else {
                "jpg"
            };
            b.add(&format!("receipts/{}.{}", r.number, ext), &r.original)?;
        }
        b.finish()
    })
    .await
    .map_err(|_| INTERNAL)?
}
