//! PLAN §6.5. Task policy lives here, including the explicit panel override.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Local,
    Cloud,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    QuickCheck,
    Summarize,
    Proofread,
    Classify,
    ImproveSearch,
    ReceiptOcr,
    ExtractTasks,
    FindRule,
    ReviewDocument,
    AssessBudgetFit,
    InterpretRules,
    DraftMinutes,
    DraftDocument,
    CompareReceipt,
    Chat,
    QuickAnswer,
}

impl Task {
    fn policy(self) -> (&'static str, Route) {
        use Route::{Cloud, Local};
        match self {
            Self::QuickCheck => ("quick_check", Local),
            Self::Summarize => ("summarize", Local),
            Self::Proofread => ("proofread", Local),
            Self::Classify => ("classify", Local),
            Self::ImproveSearch => ("improve_search", Local),
            Self::ReceiptOcr => ("receipt_ocr", Local),
            Self::ExtractTasks => ("extract_tasks", Local),
            Self::FindRule => ("find_rule", Local),
            Self::ReviewDocument => ("review_document", Cloud),
            Self::AssessBudgetFit => ("assess_budget_fit", Cloud),
            Self::InterpretRules => ("interpret_rules", Cloud),
            Self::DraftMinutes => ("draft_minutes", Cloud),
            Self::DraftDocument => ("draft_document", Cloud),
            Self::CompareReceipt => ("compare_receipt", Cloud),
            Self::Chat => ("chat", Cloud),
            Self::QuickAnswer => ("quick_answer", Local),
        }
    }

    pub fn key(self) -> &'static str {
        self.policy().0
    }

    pub fn route(self) -> Route {
        self.policy().1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Google,
    Ollama,
}

impl Provider {
    pub fn key(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Google => "google",
            Self::Ollama => "ollama",
        }
    }

    pub fn route(self) -> Route {
        match self {
            Self::Ollama => Route::Local,
            Self::OpenAi | Self::Anthropic | Self::Google => Route::Cloud,
        }
    }
}
