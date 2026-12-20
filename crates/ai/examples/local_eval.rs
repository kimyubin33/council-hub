//! Run the same non-personal Korean evaluation set through both local models.
//! No automatic pulling, remote service, database or prompt/response log.
use ai::{
    AiProvider, Event, Message, Request, Task,
    ollama::{Ollama, State, Variant},
};
use futures_util::StreamExt;
use std::{error::Error, time::Instant};

#[derive(serde::Deserialize)]
struct Case {
    #[serde(default)]
    source: String,
    #[serde(default)]
    blocked: bool,
    task: Task,
    text: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    edit: Option<[String; 2]>,
    check: Vec<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut cases: Vec<Case> = serde_json::from_str(include_str!("local_eval/cases.json"))?;
    cases.extend(serde_json::from_str::<Vec<Case>>(include_str!(
        "local_eval/documents.json"
    ))?);
    let mut models = Vec::new();
    match std::env::args().nth(1).as_deref() {
        Some("e2b") => models.push(Variant::E2b),
        Some("e4b") => models.push(Variant::E4b),
        None => models.extend([Variant::E4b, Variant::E2b]),
        _ => return Err("e4b 또는 e2b를 지정하세요.".into()),
    }
    for variant in models {
        let provider = Ollama::new(variant)?;
        if provider.state().await? != State::Ready {
            return Err(format!("{} 모델이 필요합니다.", variant.tag()).into());
        }
        let mut matched = 0;
        for (i, case) in cases.iter().enumerate() {
            let mut input = case.text.clone();
            if let Some([before, after]) = &case.edit {
                if !input.contains(before) {
                    return Err("편집 위치를 확인하세요.".into());
                }
                input = input.replacen(before, after, 1);
            }
            if !case.question.is_empty() {
                input += &format!("\n질문: {}", case.question);
            }
            let start = Instant::now();
            let result = provider
                .stream(Request::new(case.task, vec![Message::User(input)], 256)?)
                .await;
            if case.blocked {
                if !matches!(result, Err(ai::ProviderError::Rejected)) {
                    return Err("결재자 판단이 차단되지 않았습니다.".into());
                }
                println!("{} {:02} blocked {}", variant.tag(), i + 1, case.source);
                continue;
            }
            let mut events = result?;
            let mut answer = String::new();
            let mut complete = false;
            while let Some(event) = events.next().await {
                match event? {
                    Event::Text(t) => answer.push_str(&t),
                    Event::Finished(_) => complete = true,
                }
            }
            if !complete {
                return Err("미완성 응답".into());
            }
            let hit = case
                .check
                .iter()
                .all(|group| group.split('|').any(|word| answer.contains(word)));
            matched += usize::from(hit);
            println!(
                "{} {:02} {} {} {}ms {} {}",
                variant.tag(),
                i + 1,
                case.task.key(),
                if hit { "hit" } else { "review" },
                start.elapsed().as_millis(),
                case.source,
                answer.trim().replace('\n', " / ")
            );
        }
        println!(
            "{} keyword matches {matched}/{} (manual review required)",
            variant.tag(),
            cases.iter().filter(|c| !c.blocked).count()
        );
    }
    Ok(())
}

#[test]
fn distinct_work_documents() -> Result<(), Box<dyn Error>> {
    let cases: Vec<Case> = serde_json::from_str(include_str!("local_eval/documents.json"))?;
    let mut names = std::collections::BTreeSet::new();
    for case in cases {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs")
            .join(format!("{}.md", case.source));
        assert!(
            std::fs::read_to_string(file)?.contains(&case.text),
            "{}",
            case.source
        );
        assert!(names.insert(case.source));
    }
    assert_eq!(names.len(), 20);
    Ok(())
}

#[test]
fn evaluation_uses_source_passages_and_covers_seven_tasks() -> Result<(), Box<dyn Error>> {
    let cases: Vec<Case> = serde_json::from_str(include_str!("local_eval/cases.json"))?;
    let rules = include_str!("../../../규율.md");
    let plan = include_str!("../../../PLAN.md");
    let mut tasks = std::collections::BTreeSet::new();
    for (i, c) in cases.iter().enumerate() {
        tasks.insert(c.task.key());
        if c.task != Task::ReceiptOcr {
            assert!(
                rules.contains(&c.text) || plan.contains(&c.text),
                "case {}",
                i + 1
            );
        }
    }
    assert_eq!(tasks.len(), 7);
    assert_eq!(
        cases.iter().filter(|c| c.task != Task::ReceiptOcr).count(),
        20
    );
    Ok(())
}
