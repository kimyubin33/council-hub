use super::*;
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub(super) struct Queue {
    session: u64,
    revision: u64,
    known: [Option<HashMap<String, (usize, i64)>>; 3],
    prefs: Option<Preferences>,
    pending: VecDeque<Item>,
    pub active: Option<Delivery>,
    deferred: bool,
    serial: u64,
    pub route: Option<(u64, String)>,
}

pub(super) struct Delivery {
    pub frame: Frame,
    items: Vec<Item>,
    pub clicked: Option<bool>,
    pub preview: bool,
}

fn count(items: &[Item]) -> usize {
    items.iter().map(|i| i.count).sum()
}
fn combine(items: &[Item]) -> Card {
    if count(items) == 1 {
        return items[0].card.clone();
    }
    let mut labels = vec![];
    for (kind, name) in [
        ("requested", "결재 요청"),
        ("delegation", "대행"),
        ("result", "결재 결과"),
        ("mention", "언급"),
        ("deadline", "기한"),
        ("original", "원본 확인"),
    ] {
        let n: usize = items
            .iter()
            .filter(|i| i.card.kind.category() == kind)
            .map(|i| i.count)
            .sum();
        if n > 0 {
            labels.push(format!("{name} {n}건"));
        }
    }
    let detail = if labels.len() <= 3 {
        labels.join(" · ")
    } else {
        format!("{} 외 {}종", labels[..2].join(" · "), labels.len() - 2)
    };
    Card {
        kind: Kind::Summary,
        title: format!("새 알림 {}건", count(items)),
        detail,
    }
}
impl Queue {
    pub fn sync(&mut self, s: Snapshot) {
        if s.session < self.session || (s.session == self.session && s.revision <= self.revision) {
            return;
        }
        if s.session != self.session {
            *self = Self {
                session: s.session,
                serial: self.serial,
                ..Default::default()
            };
        }
        self.revision = s.revision;
        if let Some(p) = s.prefs {
            self.prefs = Some(p);
        }
        // Each stream starts at its first successful snapshot. Reconnecting
        // updates it, but does not replay every unread item from last term.
        for (slot, items) in self.known.iter_mut().zip([s.inbox, s.rooms, s.work]) {
            let Some(items) = items else {
                continue;
            };
            let next = items
                .iter()
                .map(|i| (i.key.clone(), (i.count, i.latest)))
                .collect();
            let Some(old) = slot.replace(next) else {
                continue;
            };
            for mut item in items.into_iter().rev() {
                let (prev, latest) = old.get(&item.key).copied().unwrap_or_default();
                if item.count == 0 || (item.count <= prev && item.latest <= latest) {
                    continue;
                }
                item.count = item.count.saturating_sub(prev).max(1);
                self.pending.push_back(item);
            }
        }
        self.prune();
    }
    fn prune(&mut self) {
        let valid = |i: &Item| {
            self.prefs.as_ref().is_none_or(|p| p.enabled(i.card.kind))
                && self.known.iter().flatten().any(|m| m.contains_key(&i.key))
        };
        self.pending.retain(&valid);
        if self.active.as_ref().is_some_and(|d| {
            !d.preview
                && d.clicked.is_none()
                && (d.items.iter().any(|i| !valid(i))
                    || self.prefs.as_ref().is_some_and(|p| {
                        d.frame.mascot != p.mascot || d.frame.reduced != p.reduced
                    }))
        }) {
            self.defer();
            self.pending.retain(|i| {
                self.prefs.as_ref().is_none_or(|p| p.enabled(i.card.kind))
                    && self.known.iter().flatten().any(|m| m.contains_key(&i.key))
            });
        }
        // A room can be partially read while the overlay is suppressed.
        let mut remaining: HashMap<&str, usize> = HashMap::new();
        for i in self.pending.iter_mut().rev() {
            let left = remaining.entry(&i.key).or_insert_with(|| {
                self.known
                    .iter()
                    .flatten()
                    .find_map(|m| m.get(&i.key))
                    .map_or(0, |p| p.0)
            });
            i.count = i.count.min(*left);
            *left -= i.count;
        }
        self.pending.retain(|i| i.count > 0);
        if self.pending.is_empty() {
            self.deferred = false;
        }
    }
    pub fn ready(&self) -> bool {
        self.active.is_none() && self.prefs.is_some() && !self.pending.is_empty()
    }
    pub fn blocked(&self, minute: u16) -> bool {
        self.prefs.as_ref().is_none_or(|p| p.quiet_at(minute))
    }
    pub fn defer(&mut self) {
        if let Some(active) = self.active.take()
            && !active.preview
            && active.clicked.is_none()
        {
            for i in active.items.into_iter().rev() {
                self.pending.push_front(i);
            }
        }
        self.deferred = !self.pending.is_empty();
    }
    pub fn start(&mut self, blocked: bool) -> Option<Frame> {
        if !self.ready() {
            return None;
        }
        if blocked {
            self.deferred = true;
            return None;
        }
        let prefs = self.prefs.clone()?;
        let items = if self.deferred || self.pending.iter().map(|i| i.count).sum::<usize>() >= 3 {
            self.deferred = false;
            let mut all: Vec<_> = self.pending.drain(..).collect();
            all.sort_by_key(|i| !i.card.kind.priority());
            all
        } else {
            let mut item = self.pending.pop_front()?;
            if item.count > 1 {
                // Two mentions can arrive in a single unread-room snapshot.
                // Preserve both deliveries until the room is actually read.
                item.count -= 1;
                self.pending.push_front(item.clone());
                item.count = 1;
            }
            vec![item]
        };
        let card = combine(&items);
        self.install(card, items, prefs, false)
    }
    pub fn preview(&mut self, prefs: Preferences, kind: Kind) -> Option<Frame> {
        if self.active.is_some() {
            return None;
        }
        let (title, detail) = match kind {
            Kind::Approved => ("최종 통과", "새내기 환영회 행사 계획서"),
            Kind::Deadline => ("할 일 기한 임박", "내일까지 행사 장소 예약 확인"),
            _ => ("결재 요청", "봄 축제 부스 운영 계획서"),
        };
        self.install(
            Card {
                kind,
                title: title.into(),
                detail: detail.into(),
            },
            vec![],
            prefs,
            true,
        )
    }
    fn install(
        &mut self,
        card: Card,
        items: Vec<Item>,
        p: Preferences,
        preview: bool,
    ) -> Option<Frame> {
        self.serial += 1;
        let frame = Frame {
            id: self.serial,
            card,
            mascot: p.mascot,
            reduced: p.reduced,
        };
        self.active = Some(Delivery {
            frame: frame.clone(),
            items,
            clicked: None,
            preview,
        });
        Some(frame)
    }
    pub fn finish(&mut self, id: u64) -> bool {
        if self.active.as_ref().is_none_or(|d| d.frame.id != id) {
            return false;
        }
        let Some(d) = self.active.take() else {
            return false;
        };
        if d.clicked != Some(true) {
            return false;
        }
        let key = if d.preview {
            "preview".into()
        } else if d.items.len() == 1 {
            d.items[0].key.clone()
        } else {
            "bell".into()
        };
        self.route = Some((self.session, key));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn make(key: &str, kind: Kind) -> Item {
        Item {
            key: key.into(),
            card: Card {
                kind,
                title: key.into(),
                detail: "안내".into(),
            },
            count: 1,
            latest: 0,
        }
    }
    fn data(revision: u64, items: Vec<Item>) -> Snapshot {
        Snapshot {
            session: 1,
            revision,
            prefs: Some(Preferences::default()),
            work: Some(items),
            ..Default::default()
        }
    }
    #[test]
    fn no_history_replay_stale_updates_or_cross_session_clicks() {
        let mut q = Queue::default();
        let item = make("a", Kind::Original);
        q.sync(data(1, vec![item.clone()]));
        assert!(!q.ready());
        q.sync(data(3, vec![item.clone(), make("b", Kind::Requested)]));
        q.sync(data(2, vec![]));
        let x = q.start(false).unwrap();
        assert_eq!(x.card.title, "b");
        q.sync(Snapshot {
            session: 2,
            revision: 1,
            ..Default::default()
        });
        assert!(!q.finish(x.id) && !q.ready());
        q.sync(data(9, vec![item]));
        assert!(!q.ready());
    }
    #[test]
    fn muted_items_do_not_queue_and_mandatory_items_wait_until_morning() {
        let mut q = Queue::default();
        q.sync(data(1, vec![]));
        let mut s = data(
            2,
            vec![
                make("d", Kind::Delegation),
                make("a", Kind::Requested),
                make("b", Kind::Mention),
                make("r", Kind::Approved),
            ],
        );
        s.prefs = Some(Preferences {
            quiet: Some([1320, 480]),
            app: vec!["requested".into(), "delegation".into(), "result".into()],
            mascot: false,
            reduced: true,
        });
        q.sync(s);
        assert!(q.blocked(1320) && q.blocked(0) && q.blocked(479) && !q.blocked(480));
        assert!(q.start(true).is_none());
        let f = q.start(false).unwrap();
        assert_eq!(f.card.detail, "결재 요청 1건 · 대행 1건 · 언급 1건");
        assert!(!f.mascot && f.reduced);
        q.active.as_mut().unwrap().clicked = Some(true);
        assert!(q.finish(f.id));
        assert_eq!(q.route, Some((1, "bell".into())));
    }
    #[test]
    fn two_deliveries_close_independently_and_resolved_items_disappear() {
        let mut q = Queue::default();
        q.sync(data(1, vec![]));
        let items = vec![make("2", Kind::Approved), make("1", Kind::Deadline)];
        q.sync(data(2, items.clone()));
        let first = q.start(false).unwrap();
        assert_eq!(first.card.title, "1");
        assert!(!q.finish(first.id));
        assert!(q.route.is_none());
        assert_eq!(q.start(false).unwrap().card.kind.face(), "joy");
        q.defer();
        q.sync(data(3, vec![]));
        assert!(!q.ready() && q.active.is_none());
    }
    #[test]
    fn two_mentions_keep_individual_routes_before_the_summary_threshold() {
        let mut q = Queue::default();
        q.sync(data(1, vec![]));
        let mut i = make("room", Kind::Mention);
        i.count = 2;
        q.sync(data(2, vec![i]));
        let f = q.start(false).unwrap();
        assert_eq!(f.card.kind, Kind::Mention);
        q.finish(f.id);
        let f = q.start(false).unwrap();
        assert_eq!(f.card.kind, Kind::Mention);
        q.sync(data(3, vec![]));
        assert!(q.active.is_none() && !q.ready());
    }
    #[test]
    fn mentions_are_counted_as_deltas_and_full_screen_holds_the_whole_batch() {
        let mut q = Queue::default();
        let mut i = make("room", Kind::Mention);
        i.count = 4;
        q.sync(data(1, vec![i.clone()]));
        i.count = 7;
        q.sync(data(2, vec![i.clone()]));
        assert!(q.start(true).is_none());
        assert_eq!(q.start(false).unwrap().card.title, "새 알림 3건");
        q.defer();
        i.count = 1;
        q.sync(data(3, vec![i.clone()]));
        let f = q.start(false).unwrap();
        assert_eq!(f.card.kind, Kind::Mention);
        q.active.as_mut().unwrap().clicked = Some(true);
        assert!(q.finish(f.id));
        assert_eq!(q.route, Some((1, "room".into())));
        i.latest = 42;
        q.sync(data(4, vec![i]));
        assert!(q.ready());
    }
}
