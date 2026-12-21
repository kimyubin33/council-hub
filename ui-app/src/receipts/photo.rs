//! Detect light paper on a darker surface. The small luma buffer is for
//! analysis only. Never resample, overwrite or upload the preview as evidence.
use crate::view::plain;
use core_types::{ExpenseId, Money, ReceiptId};
use serde::Deserialize;
use serde_json::{Value, json};
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Scan {
    pub crop: Option<[usize; 4]>,
    pub clear: bool,
}

pub fn detect(luma: &[u8], w: usize, h: usize) -> Scan {
    if !(64..=512).contains(&w) || !(64..=512).contains(&h) || w * h != luma.len() {
        return Scan::default();
    }
    let mut rim = Vec::new();
    let mut bins = [0usize; 256];
    for (i, &light) in luma.iter().enumerate() {
        bins[light as usize] += 1;
        let (x, y) = (i % w, i / w);
        if x < 3 || y < 3 || x >= w - 3 || y >= h - 3 {
            rim.push(light);
        }
    }
    rim.sort_unstable();
    let dark = usize::from(rim[rim.len() / 2]);
    let mut count = 0;
    let white = bins
        .iter()
        .position(|n| {
            count += n;
            count >= w * h * 9 / 10
        })
        .unwrap_or_default();
    if white < dark + 32 {
        return Scan::default();
    }
    let threshold = ((white + dark) / 2) as u8;
    let mut seen = vec![false; luma.len()];
    let mut stack = Vec::new();
    let mut largest = 0;
    let mut bounds = None;
    for i in 0..luma.len() {
        if seen[i] || luma[i] < threshold {
            continue;
        }
        let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
        let mut size = 0;
        stack.push(i);
        seen[i] = true;
        while let Some(at) = stack.pop() {
            let (x, y) = (at % w, at / w);
            l = l.min(x);
            t = t.min(y);
            r = r.max(x);
            b = b.max(y);
            size += 1;
            for next in [at.saturating_sub(w), at + w, at.saturating_sub(1), at + 1] {
                if next < luma.len()
                    && !seen[next]
                    && (next % w).abs_diff(x) <= 1
                    && luma[next] >= threshold
                {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        if size > largest {
            largest = size;
            bounds = Some((l, t, r + 1, b + 1));
        }
    }
    let Some((l, t, r, b)) = bounds else {
        return Scan::default();
    };
    let (width, height) = (r - l, b - t);
    // Reject clipped edges, tiny highlights and narrow disconnected streaks.
    if l < 3
        || t < 3
        || r + 3 > w
        || b + 3 > h
        || width < 36
        || height < 36
        || largest < w * h / 12
        || largest * 3 < width * height
        || l > w / 2
        || r < w / 2
        || t > h / 2
        || b < h / 2
    {
        return Scan::default();
    }
    let pad = (w.min(h) / 48).max(3);
    let (x, y) = (l.saturating_sub(pad), t.saturating_sub(pad));
    // Ignore the outline itself when measuring high-frequency text contrast.
    let mut edges = 0;
    let mut bands = [false; 10];
    for j in t + height / 8..b - height / 8 {
        for k in l + width / 6..r - width / 6 {
            let i = j * w + k;
            if luma[i]
                .abs_diff(luma[i - 1])
                .max(luma[i].abs_diff(luma[i - w]))
                >= 36
            {
                edges += 1;
                bands[(j - t) * 10 / height] = true;
            }
        }
    }
    Scan {
        crop: Some([x, y, (r + pad).min(w) - x, (b + pad).min(h) - y]),
        clear: edges > width * height / 350 && bands.iter().filter(|v| **v).count() >= 2,
    }
}

#[derive(Deserialize)]
pub struct Choice {
    pub id: ExpenseId,
    pub title: String,
    amount: String,
    planned_on: String,
    mine: bool,
    status: String,
}
impl Choice {
    pub fn button(&self, index: usize) -> String {
        let amount = self.amount.parse::<Money>().unwrap_or(Money::ZERO);
        format!(
            r#"<button class="item" id="cam-pick-{index}"><span class="item-text"><b>{}</b><small>{} · 결의 금액 {amount}</small></span>선택</button>"#,
            plain(&self.title),
            plain(&self.planned_on)
        )
    }
}
pub fn choices(data: &Value) -> Vec<Choice> {
    if data["can_submit"] != true {
        return vec![];
    }
    serde_json::from_value::<Vec<Choice>>(data["requests"].clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.mine && r.status == "Approved")
        .collect()
}
pub fn editable(data: &Value, id: ExpenseId) -> bool {
    data["id"] == json!(id)
        && data["can_submit"] == true
        && (data.get("status").is_some_and(Value::is_null) || data["status"] == "Returned")
}
pub fn registered(data: &Value) -> Option<String> {
    serde_json::from_value::<ReceiptId>(data["id"].clone()).ok()?;
    let number = plain(data["number"].as_str()?.trim());
    if number.is_empty() {
        return None;
    }
    let duplicate = if data["duplicate"] == true {
        "<p>중복 가능성이 있습니다. 정산 내역에서 같은 영수증을 확인하세요.</p>"
    } else {
        ""
    };
    let late = if data["late"] == true {
        "<p>촬영 등록 기한을 넘겼습니다.</p>"
    } else {
        ""
    };
    Some(format!(
        r#"<div class="cam-result"><small>증빙 번호</small><strong>{number}</strong><p>종이 원본 여백에 번호를 적어 총무부에 제출하세요. 실물 대조 후 정산을 확정할 수 있습니다.</p>{duplicate}{late}<button id="cam-settlement" class="primary">정산 내역 보기</button></div>"#
    ))
}
