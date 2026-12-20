use super::*;
use serde_json::json;
#[test]
fn sharing_and_task_actions_are_scoped_and_escaped() {
    let w = json!({"total":3,"members":[{"name":"<기획>","units":3,"department":"운영","unbalanced":true}],"chair":true,"periods":[]});
    let text = detail(&w);
    assert!(
        text.contains("1.5") && text.contains("&lt;기획&gt;") && text.contains("hb-edit-exams")
    );
    assert!(exam_editor(&w).contains("hb-exam-3"));
    let mut t = json!({"id":"item","backup_id":"pair","weight":3,"stage":0,"handoff":"requested","alternate":true,"reason":"<사유>"});
    let options = controls(&t, &w);
    assert!(
        options.contains("&lt;사유&gt;")
            && options.contains("hb-work-accept-item")
            && !options.contains("hb-work-cancel")
    );
    t["alternate"] = json!(false);
    t["mine"] = json!(true);
    assert!(!controls(&t, &w).contains("hb-work-accept-item"));
    t["stage"] = json!(3);
    t["handoff"] = Value::Null;
    assert!(controls(&t, &w).contains("hb-work-reassign-item"));
    assert!(form(&t, &w, "reassign", "2026-12-20").contains("hb-record"));
    assert!(form(&t, &w, "request", "2026-12-20").contains("hb-reason"));
}
