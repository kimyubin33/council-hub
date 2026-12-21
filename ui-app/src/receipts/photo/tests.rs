use super::*;
use serde_json::json;

fn paper(x0: usize, clear: bool) -> Vec<u8> {
    let mut image = vec![40; 200 * 300];
    for y in 28..273 {
        let left = x0 + y / 30;
        for x in left..left + 100 {
            image[y * 200 + x] = if clear && y % 12 < 2 && x > left + 10 && x < left + 90 {
                18
            } else {
                232
            };
        }
    }
    image[1] = 255;
    image
}

#[test]
fn preview_preserves_the_tilted_paper_and_ignores_a_bright_speck() {
    let image = paper(43, true);
    let scan = detect(&image, 200, 300);
    assert!(scan.clear);
    let Some([x, y, w, h]) = scan.crop else {
        panic!("cropped sheet")
    };
    assert!(x > 25 && x < 43 && y > 10 && y < 28);
    assert!((152..180).contains(&(x + w)) && (273..292).contains(&(y + h)));
    assert_eq!(image, paper(43, true));
}

#[test]
fn missing_edges_and_faint_print_do_not_pass_silently() {
    assert!(detect(&paper(0, true), 200, 300).crop.is_none());
    assert!(!detect(&paper(40, false), 200, 300).clear);
    assert!(!detect(&[70; 100], 10, 10).clear);
    assert!(!detect(&[], usize::MAX, 5).clear);
}

#[test]
fn only_my_approved_expenses_are_candidates() {
    let id = ExpenseId::generate();
    let row = json!({"id":id,"mine":true,"title":"<지출>","status":"Approved","amount":"9500","planned_on":"2026-12-01"});
    let mut other = row.clone();
    other["mine"] = json!(false);
    let mut waiting = row.clone();
    waiting["status"] = json!("InReview");
    let mut data = json!({"can_submit":true,"requests":[other,waiting,row]});
    let items = choices(&data);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, id);
    assert!(items[0].button(0).contains("&lt;지출&gt;"));
    data["can_submit"] = json!(false);
    assert!(choices(&data).is_empty());
}

#[test]
fn recheck_target_and_server_number_before_success() {
    let id = ExpenseId::generate();
    let mut result = json!({"id":id,"can_submit":true,"status":null});
    assert!(editable(&result, id));
    assert!(!editable(&json!({"id":id,"can_submit":true}), id));
    assert!(!editable(&result, ExpenseId::generate()));
    result["status"] = json!("Posted");
    assert!(!editable(&result, id));
    result["status"] = json!("Returned");
    assert!(editable(&result, id));
    result["can_submit"] = json!(false);
    assert!(!editable(&result, id));
    assert!(registered(&json!({})).is_none());
    let Some(output) = registered(
        &json!({"id":core_types::ReceiptId::generate(),"number":"2026-0018","duplicate":true}),
    ) else {
        panic!("server receipt")
    };
    assert!(output.contains("2026-0018") && output.contains("중복"));
}
