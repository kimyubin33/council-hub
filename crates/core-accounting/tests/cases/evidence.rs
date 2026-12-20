use super::*;
use sha2::{Digest, Sha256};

fn ready() -> ClosingChecks {
    ClosingChecks {
        bank_difference: 0,
        unexplained_advances: 0,
        chain_valid: true,
    }
}

#[test]
fn original_bytes_and_manual_review_are_required_even_with_ocr() {
    let c = Council::new();
    let mut upload = c.upload();
    for kind in [
        Original::Photo {
            all_corners: false,
            sharp: true,
        },
        Original::Photo {
            all_corners: true,
            sharp: false,
        },
    ] {
        upload.kind = kind;
        assert_eq!(
            Receipt::capture(upload, &c.lead, b"retake").unwrap_err(),
            Error::Retake
        );
    }
    let upload = c.upload();
    assert_eq!(
        Receipt::capture(upload, &c.lead, b"").unwrap_err(),
        Error::MissingOriginal
    );
    assert_eq!(
        Receipt::capture(
            Upload {
                serial: 0,
                ..upload
            },
            &c.lead,
            b"x"
        )
        .unwrap_err(),
        Error::InvalidDetails
    );
    let mut r = Receipt::capture(upload, &c.lead, b"raw bytes").unwrap();
    let digest: [u8; 32] = Sha256::digest(b"raw bytes").into();
    assert_eq!(r.file(), upload.file);
    assert_eq!(r.digest(), digest);
    assert_eq!(r.number(), "2026-0147");
    assert_eq!(r.submit_paper("2026-0147"), Err(Error::Unverified));
    for invalid in [
        Details {
            vendor: " ".into(),
            ..details()
        },
        Details {
            amount: Money::ZERO,
            ..details()
        },
        Details {
            spent_on: day(5),
            ..details()
        },
    ] {
        assert_eq!(r.verify_details(invalid), Err(Error::InvalidDetails));
    }
    r.verify_details(details()).unwrap();
    assert_eq!(r.verify_details(details()), Err(Error::AlreadyReviewed));
    assert_eq!(r.digest(), digest);
}

#[test]
fn photo_and_electronic_original_both_need_numbered_paper_and_storage() {
    let mut c = Council::new();
    let (doc, binding) = c.approved("지출 결의");
    for kind in [c.upload().kind, Original::Electronic] {
        let mut r = Receipt::capture(Upload { kind, ..c.upload() }, &c.lead, b"original").unwrap();
        r.verify_details(details()).unwrap();
        assert_eq!(
            c.post(&doc, binding, c.cashier, std::slice::from_ref(&r)),
            Err(Error::MissingOriginal)
        );
        assert_eq!(
            r.confirm(&c.book, &c.second, "3권"),
            Err(Error::PaperRequired)
        );
        assert_eq!(r.submit_paper("2026-0148"), Err(Error::WrongNumber));
        r.submit_paper("2026-0147").unwrap();
        assert_eq!(
            r.confirm(&c.book, &c.second, " "),
            Err(Error::MissingLocation)
        );
        assert_eq!(r.status(), ReceiptStatus::Captured);
        r.confirm(&c.book, &c.second, "2학기 3권").unwrap();
        assert_eq!(r.status(), ReceiptStatus::OriginalConfirmed);
        assert_eq!(r.reviewer(), Some(c.second.user_id));
        assert_eq!(r.location(), Some("2학기 3권"));
        assert_eq!(
            r.mismatch(&c.book, &c.second, "다시 대조"),
            Err(Error::AlreadyReviewed)
        );
        c.post(&doc, binding, c.cashier, &[r]).unwrap();
    }
}

#[test]
fn uploader_and_spender_cannot_check_their_own_original() {
    let mut c = Council::new();
    let (doc, binding) = c.approved("지출 결의");
    let upload = Upload {
        spender: c.cashier.user_id,
        ..c.upload()
    };
    let mut r = Receipt::capture(upload, &c.second, b"paper").unwrap();
    r.verify_details(details()).unwrap();
    r.submit_paper("2026-0147").unwrap();
    for actor in [c.cashier, c.second, c.chair, c.lead, Council::new().cashier] {
        assert_eq!(r.confirm(&c.book, &actor, "3권"), Err(Error::Forbidden));
    }
    let mut r = Receipt::capture(upload, &c.cashier, b"paper").unwrap();
    r.verify_details(details()).unwrap();
    r.submit_paper("2026-0147").unwrap();
    r.confirm(&c.book, &c.second, "3권").unwrap();
    let receipts = [r];
    assert_eq!(
        c.post(&doc, binding, c.cashier, &receipts),
        Err(Error::Forbidden)
    );
    c.post(&doc, binding, c.second, &receipts).unwrap();
}

#[test]
fn mismatch_must_have_a_reason_and_returns_the_whole_settlement() {
    let c = Council::new();
    let mut r = c.pending();
    r.submit_paper("2026-0147").unwrap();
    assert_eq!(
        r.mismatch(&c.book, &c.cashier, " "),
        Err(Error::ReasonRequired)
    );
    r.mismatch(&c.book, &c.cashier, "날짜가 다름").unwrap();
    assert_eq!(r.status(), ReceiptStatus::Mismatch);
    assert_eq!(r.reason(), Some("날짜가 다름"));
    assert_eq!(
        r.confirm(&c.book, &c.cashier, "3권"),
        Err(Error::AlreadyReviewed)
    );
    let rs = [r];
    assert_eq!(c.settlement(&rs).check_evidence(), Err(Error::Mismatch));
    assert_eq!(ready().check(&[c.settlement(&rs)]), Err(Error::Mismatch));
}

#[test]
fn only_the_matching_jointly_approved_loss_report_can_replace_paper() {
    let mut c = Council::new();
    let (doc, binding) = c.approved("지출 결의");
    let (mut report, approval) = c.submit(c.lead, "원본 분실 사유서");
    let mut r = c.pending();
    let loss = LossReport {
        receipt: r.id(),
        approval,
    };
    c.approve(&mut report, approval, c.chair);
    assert_eq!(r.accept_loss(loss, &report), Err(Error::Unapproved));
    c.approve(&mut report, approval, c.vice);
    let unrelated = LossReport {
        receipt: ReceiptId::generate(),
        approval,
    };
    assert_eq!(r.accept_loss(unrelated, &report), Err(Error::Unapproved));
    assert_eq!(r.accept_loss(loss, &doc), Err(Error::Unapproved));
    assert_eq!(r.status(), ReceiptStatus::Captured);
    r.accept_loss(loss, &report).unwrap();
    assert_eq!(r.status(), ReceiptStatus::Lost);
    assert_eq!(r.location(), None);
    let rs = [r];
    c.post(&doc, binding, c.cashier, &rs).unwrap();
    assert_eq!(
        c.post(&report, approval, c.cashier, &rs),
        Err(Error::Unapproved)
    );
    let summary = ready().check(&[c.settlement(&rs)]).unwrap();
    assert_eq!(summary.losses, vec![loss]);
    let mut archive = Manifest::default();
    for item in [
        ArchiveItem::LedgerCsv,
        ArchiveItem::ClosingPdf,
        ArchiveItem::ApprovalPdf(binding.target.version),
    ] {
        archive.add(item, b"document").unwrap();
    }
    archive
        .add(
            ArchiveItem::OriginalFile(rs[0].file()),
            b"unchanged original",
        )
        .unwrap();
    assert_eq!(
        archive.check(&rs, &[binding]),
        Err(Error::IncompleteArchive)
    );
    archive
        .add(ArchiveItem::ApprovalPdf(approval.target.version), b"loss")
        .unwrap();
    archive.handover(&rs, &[binding], &[]).unwrap();
}

#[test]
fn one_missing_original_blocks_the_entire_split_purchase() {
    let mut c = Council::new();
    let (doc, binding) = c.approved("지출 결의");
    let receipt = |serial, amount| {
        let upload = Upload {
            serial,
            ..c.upload()
        };
        let mut r = Receipt::capture(upload, &c.lead, &serial.to_be_bytes()).unwrap();
        r.verify_details(Details {
            amount: won(amount),
            ..details()
        })
        .unwrap();
        r.submit_paper(&r.number()).unwrap();
        r
    };
    let mut rs = [receipt(147, 3_500), receipt(148, 6_500)];
    rs[0].confirm(&c.book, &c.cashier, "1권").unwrap();
    assert_eq!(
        c.post(&doc, binding, c.cashier, &rs),
        Err(Error::MissingOriginal)
    );
    assert_eq!(
        ready().check(&[c.settlement(&rs)]),
        Err(Error::MissingOriginal)
    );
    rs[1].confirm(&c.book, &c.second, "2권").unwrap();
    c.post(&doc, binding, c.cashier, &rs).unwrap();
    ready().check(&[c.settlement(&rs)]).unwrap();
    rs[1] = receipt(149, i64::MAX);
    rs[1].confirm(&c.book, &c.second, "2권").unwrap();
    assert_eq!(c.settlement(&rs).check_evidence(), Err(Error::Overflow));
}

#[test]
fn close_checks_all_expenses_including_missing_or_reused_receipts() {
    let c = Council::new();
    let r = [c.confirmed()];
    let pending = [c.pending()];
    let other = Council::new();
    let complete = c.settlement(&r);
    assert_eq!(
        ready().check(&[c.settlement(&[])]),
        Err(Error::MissingOriginal)
    );
    assert_eq!(
        ready().check(&[c.settlement(&pending)]),
        Err(Error::MissingOriginal)
    );
    assert_eq!(
        ready().check(&[complete, other.settlement(&r)]),
        Err(Error::WrongExpense)
    );
    assert_eq!(ready().check(&[complete, complete]), Err(Error::Duplicate));
    assert_eq!(
        Settlement {
            actual: won(20_000),
            receipts: &[r[0].clone(), r[0].clone()],
            ..complete
        }
        .check_evidence(),
        Err(Error::Duplicate)
    );
    assert_eq!(
        Settlement {
            actual: won(10_001),
            ..complete
        }
        .check_evidence(),
        Err(Error::AmountMismatch)
    );
    let more = [other.pending()];
    assert_eq!(
        ready().check(&[complete, other.settlement(&more)]),
        Err(Error::MissingOriginal)
    );
    assert_eq!(
        ready().check(&[complete, other.settlement(&[other.confirmed()])]),
        Err(Error::Forbidden)
    );
    for blocked in [
        ClosingChecks {
            bank_difference: -1,
            ..ready()
        },
        ClosingChecks {
            unexplained_advances: 1,
            ..ready()
        },
        ClosingChecks {
            chain_valid: false,
            ..ready()
        },
    ] {
        assert_eq!(blocked.check(&[complete]), Err(Error::ClosingBlocked));
    }
    assert!(ready().check(&[complete]).unwrap().losses.is_empty());
}

#[test]
fn duplicates_and_late_uploads_warn_without_altering_originals() {
    let c = Council::new();
    let r = c.pending();
    assert!(!r.is_late().unwrap());
    let december = day(31);
    let january = |d| Date::from_calendar_date(2027, Month::January, d).unwrap();
    assert!(!capture_overdue(december, january(3)));
    assert!(capture_overdue(december, january(4)));
    let mut copy = c.capture();
    copy.verify_details(Details {
        vendor: "다른 곳".into(),
        ..details()
    })
    .unwrap();
    assert!(r.duplicate_of(&copy));
    let mut other = Receipt::capture(
        Upload {
            captured_on: day(5),
            serial: 148,
            ..c.upload()
        },
        &c.lead,
        b"different file",
    )
    .unwrap();
    other.verify_details(details()).unwrap();
    assert!(other.is_late().unwrap());
    assert!(r.duplicate_of(&other));
    assert!(!copy.duplicate_of(&other));
    assert!(!r.duplicate_of(&r));
    other.submit_paper("2026-0148").unwrap();
    other.confirm(&c.book, &c.cashier, "3권").unwrap();
    assert!(!advance_overdue(day(1), day(15)));
    assert!(advance_overdue(day(1), day(16)));
}
