use super::*;

fn originals(c: &Council) -> Vec<Receipt> {
    [148, 147, 149]
        .into_iter()
        .map(|serial| {
            let upload = Upload {
                serial,
                ..c.upload()
            };
            let mut r = Receipt::capture(upload, &c.lead, &serial.to_be_bytes()).unwrap();
            r.verify_details(details()).unwrap();
            r.submit_paper(&r.number()).unwrap();
            r.confirm(&c.book, &c.cashier, "학과 사무실").unwrap();
            r
        })
        .collect()
}

#[test]
fn binder_index_uses_the_term_volume_location_and_numeric_serial_range() {
    let c = Council::new();
    let rs = originals(&c);
    let binder = Binder::index(c.lead.term_id, 3, "학과 사무실", &rs).unwrap();
    assert_eq!(binder.range(), Some(("2026-0147", "2026-0149")));
    assert_eq!(binder.rows()[0].amount, won(10_000));
    assert_eq!(binder.rows()[0].id, rs[1].id());
    assert_eq!(binder.volume(), 3);
    assert_eq!(binder.location(), "학과 사무실");
    assert!(Binder::index(TermId::generate(), 3, "학과 사무실", &rs).is_err());
    assert!(Binder::index(c.lead.term_id, 3, "다른 곳", &rs).is_err());
    assert!(Binder::index(c.lead.term_id, 3, "학과 사무실", &[c.pending()]).is_err());
}

#[test]
fn only_active_officers_can_draw_and_record_a_sample_without_replacement() {
    let c = Council::new();
    let binder = Binder::index(c.lead.term_id, 3, "학과 사무실", &originals(&c)).unwrap();
    for actor in [
        c.cashier,
        c.lead,
        Member {
            archived: true,
            ..c.vice
        },
        Council::new().chair,
    ] {
        assert_eq!(
            binder.sample(&c.book, &actor, 2, |_| 0).unwrap_err(),
            Error::Forbidden
        );
    }
    assert_eq!(
        binder.sample(&c.book, &c.chair, 4, |_| 0).unwrap_err(),
        Error::InvalidSample
    );
    assert_eq!(
        binder.sample(&c.book, &c.chair, 1, |len| len).unwrap_err(),
        Error::InvalidSample
    );
    let mut sample = binder.sample(&c.book, &c.vice, 2, |_| 0).unwrap();
    let ids = sample.selected().to_vec();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(
        sample.record(&c.book, &c.cashier, ids[0], true),
        Err(Error::Forbidden)
    );
    assert_eq!(
        sample.record(&c.book, &c.vice, ReceiptId::generate(), true),
        Err(Error::InvalidSample)
    );
    sample.record(&c.book, &c.vice, ids[0], false).unwrap();
    assert_eq!(
        sample.record(&c.book, &c.vice, ids[0], true),
        Err(Error::AlreadyReviewed)
    );
    assert_eq!(sample.result(ids[0]), Some(false));
    assert_eq!(sample.result(ids[1]), None);
    sample.record(&c.book, &c.chair, ids[1], true).unwrap();
    assert_eq!(sample.checked_by(ids[1]), Some(c.chair.user_id));
}

#[test]
fn handover_needs_a_binder_and_the_complete_archive_with_matching_original_digests() {
    let mut c = Council::new();
    let (_, approval) = c.approved("지출 결의");
    let rs = [c.confirmed()];
    let mut manifest = Manifest::default();
    let check = |m: &Manifest| m.check(&rs, &[approval]);
    use ArchiveItem::*;
    let original = OriginalFile(rs[0].file());
    for item in [LedgerCsv, ClosingPdf, ApprovalPdf(approval.target.version)] {
        assert_eq!(check(&manifest), Err(Error::IncompleteArchive));
        manifest.add(item, b"test output").unwrap();
    }
    assert_eq!(check(&manifest), Err(Error::IncompleteArchive));
    let mut wrong = manifest.clone();
    wrong.add(original, b"corrected preview").unwrap();
    assert_eq!(check(&wrong), Err(Error::IncompleteArchive));
    manifest.add(original, b"unchanged original").unwrap();
    assert_eq!(manifest.add(original, b"replaced"), Err(Error::Duplicate));
    assert_eq!(manifest.digests().get(&original), Some(&rs[0].digest()));
    check(&manifest).unwrap();
    let binder = Binder::index(c.lead.term_id, 3, "2026-2 증빙철 3권", &rs).unwrap();
    assert_eq!(
        manifest.handover(&rs, &[approval], &[]),
        Err(Error::IncompleteArchive)
    );
    manifest.handover(&rs, &[approval], &[binder]).unwrap();
}

#[test]
fn end_of_term_keeps_the_index_readable_without_allowing_edits() {
    let c = Council::new();
    let archived = Member {
        archived: true,
        ..c.cashier
    };
    let r = c.confirmed();
    assert!(archived.can_read_records());
    assert_eq!(r.details().unwrap().amount, won(10_000));
    assert_eq!(
        Receipt::capture(c.upload(), &archived, b"x").unwrap_err(),
        Error::Forbidden
    );
    let mut pending = c.pending();
    pending.submit_paper(&pending.number()).unwrap();
    assert_eq!(
        pending.confirm(&c.book, &archived, "증빙철"),
        Err(Error::Forbidden)
    );
}
