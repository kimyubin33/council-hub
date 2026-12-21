# 클라우드 AI 서버 프록시

5-2에서 인증한 구성원이 질문을 보내고 현재 사용량을 조회할 수 있는 서버 API를 추가했습니다. **기본값은 꺼짐**입니다. 실제 모델 계정이나 외부 결제 없이 [모의 제공자 검사](../crates/server/src/cloud/tests.rs)와 [서버 통합 검사](../crates/server/tests/cases/ai.rs)를 실행할 수 있습니다. 방별 질문은 [5-4 AI 도우미](ai-panel.md), 서류 검토 요청과 전송 범위는 [5-5 사전 점검](ai-review.md)에서 확인하세요.

## 사용을 켜는 두 조건

1. 서버 운영자가 `COUNCIL_CLOUD_AI_ENABLED=true`와 사용할 제공자의 아래 환경 변수를 모두 지정하고 서버를 시작합니다. 키는 서버 프로세스에만 주입합니다. 앱 설정, Git 저장소, 요청 본문에 넣지 마세요.
2. 시스템 관리자가 **내 계정 → 운영 설정 → 클라우드 AI 사용 → 변경 요청**에서 1을 요청하고 학회장과 부학회장이 각각 승인합니다. 첫 서명만으로는 켜지지 않습니다. 사용을 해제할 때는 0을 요청합니다. 서버 전체의 외부 호출은 환경 변수로도 끌 수 있습니다.

개발 서버를 갱신할 때는 [DB 적용 절차](../README.md#개발용-데이터베이스)에 따라 [0026 마이그레이션](../crates/db/migrations/0026_ai_limits.sql)까지 반영합니다. 별도 실행 계정의 권한은 [권한 스크립트](../scripts/grant-journal.sql)에 정리했습니다.

| 제공자 | 서버 키 | 모델 ID | 단가 변수 접두사 |
|---|---|---|---|
| `openai` | `OPENAI_API_KEY` | `COUNCIL_OPENAI_MODEL` | `COUNCIL_OPENAI_` |
| `anthropic` | `ANTHROPIC_API_KEY` | `COUNCIL_ANTHROPIC_MODEL` | `COUNCIL_ANTHROPIC_` |
| `google` | `GOOGLE_API_KEY` | `COUNCIL_GOOGLE_MODEL` | `COUNCIL_GOOGLE_` |

각 접두사 뒤에 `INPUT_WON_PER_MILLION`, `OUTPUT_WON_PER_MILLION`을 붙인 두 변수에 입력·출력 100만 토큰당 원화 단가를 각각 양의 정수로 지정합니다. 사용할 모델의 단가와 환율 기준을 운영자가 정합니다. [환경 변수 예시](../.env.example)에는 실제 키와 가격이 없습니다. 설정이 불완전한 제공자는 목록에서 빠집니다. Google 모델에는 `models/`를 제외한 이름만 사용합니다.

[서버 어댑터](../crates/server/src/cloud/http.rs)는 [OpenAI Responses](https://developers.openai.com/api/docs/guides/streaming-responses), [Anthropic Messages](https://platform.claude.com/docs/en/build-with-claude/streaming), [Google Gemini streamGenerateContent](https://ai.google.dev/api/generate-content)의 텍스트 스트리밍 형식을 사용합니다. OpenAI 요청에는 `store: false`를 지정합니다. Anthropic은 누적 출력 토큰을 한 번만 반영하고 Google은 전체 토큰에서 입력 토큰을 뺀 값을 출력 사용량에 반영합니다. 모델의 내부 사고 내용은 전달하지 않습니다. 외부 서비스의 데이터 보관 조건은 각 서비스의 계약과 설정을 별도로 확인하세요.

## 사용량과 한도

- 한국 시간으로 요청을 시작한 달에 합산합니다. 같은 학생회 안에서는 임기가 바뀌어도 합산합니다. 기본값은 월 30,000원, 구성원 한 사람당 20%인 6,000원입니다. 개인별 상한은 전체 한도에 비율을 곱하고 원 미만을 버립니다. [공동 결재](settings.md)로 두 값을 변경할 수 있습니다.
- 서버는 동시에 들어온 요청을 학생회별로 순서대로 확인합니다. 확인된 사용액과 미확정 요청의 예상 비용을 모두 뺀 뒤, 이번 요청의 예상 비용을 확보할 수 있어야 호출합니다. 외부 응답을 기다리는 동안 DB 연결을 점유하지 않습니다.
- 전송할 문장의 UTF-8 바이트 수에 메시지당 64, 요청당 256을 더한 입력 추정치와 최대 출력 토큰을 사용합니다. 입력·출력 비용을 합친 뒤 요청당 한 번만 원 단위로 올립니다. 정상 완료하면 제공자 사용량을 바탕으로 사용액을 확정합니다.
- 제공자가 HTTP 4xx로 거부하면 확보한 금액을 돌려놓습니다. 전송 중 취소, 통신 단절, 사용량 누락, 기록 실패 등으로 비용을 알 수 없으면 그 달의 미확정 금액으로 유지합니다. 같은 요청을 재전송하면 새로 호출하지 않습니다.
- 학생회 또는 개인의 확정 사용액이 해당 한도의 80% 이상이면 학회장·부학회장·총무부장의 종 아이콘에 알림이 표시됩니다. 개인 경고에는 해당 인원수만 표시합니다. 100%에 도달하면 다음 클라우드 요청이 중단됩니다. 자체 AI로 자동 전환하지 않으며 회계·결재 기능은 그대로 동작합니다.
- **한도는 앱의 원화 추정 비용 기준입니다.** 실제 청구액은 토큰화, 캐시 단가, 환율, 계약에 따라 달라질 수 있습니다. 안전 여유를 포함해 단가를 설정하세요. 외부 제공자의 청구 금액 자체를 보장하지 않습니다.

## API 사용 방법

두 경로 모두 활성 임기 구성원의 `Authorization: Bearer …` 헤더와 `term_id`가 필요합니다. 기존 업무실 기준에 따라 학회장·부학회장·총무부장·부장이 사용할 수 있습니다. 별도 관리자, 감사, 종료 임기 계정은 사용할 수 없습니다.

### `GET /api/v1/ai/usage?term_id=…`

`enabled`, `models`, `month`, `organisation`, `personal` 및 본인의 월간 `input_tokens`와 `output_tokens`를 반환합니다. 두 한도에는 각각 `limit_won`, `spent_won`, `held_won`, `remaining_won`, `warning`이 들어 있습니다. 다른 사람의 개별 사용 내역은 조회할 수 없습니다.

### `POST /api/v1/ai/chat?term_id=…`

`Content-Type: application/json`과 `Idempotency-Key` 헤더를 보냅니다. 요청마다 새 UUID v7을 만들고 같은 요청을 재전송할 때만 같은 키를 유지합니다. 다음 예시는 외부 호출을 켜고 OpenAI 그룹을 설정했을 때 사용할 수 있는 요청 본문입니다.

```json
{
  "provider": "openai",
  "task": "chat",
  "messages": [
    {"role": "user", "text": "행사 기획서의 필수 항목을 알려 주세요."}
  ],
  "max_output_tokens": 1024
}
```

- 대화는 사용자부터 시작해 `user`, `assistant` 순으로 교대하고 사용자 질문으로 끝납니다. 최대 31개 메시지, 본문 32KiB, 출력 16~4096토큰입니다. 기본 작업은 `chat`, 기본 출력 한도는 1024토큰입니다. [작업 분담표](ai.md)의 클라우드 작업만 받습니다. 외부 URL, 시스템 지시, 도구 실행 요청, 임의의 파일 경로를 받지 않습니다.
- [전송 전 가림](../crates/server/src/cloud/mask.rs)은 모든 메시지에 적용됩니다. 전각 숫자와 보이지 않는 구분자를 정리하고 공백·하이픈·괄호 등으로 이어진 7자리 이상 숫자, 학번·계좌·전화 등 표시 바로 뒤의 4자리 이상 숫자를 `[개인정보]`로 바꿉니다. 일부 날짜와 긴 금액도 가려질 수 있습니다. 이름, 주소, 문장으로 쓴 번호 등 모든 개인정보를 식별하지 못하므로 민감한 내용은 입력하지 마세요.
- 성공 시 `text/event-stream`으로 `start`(요청 ID·모델·확보한 금액), `delta`(텍스트 조각), `done`(입출력 토큰·비용) 순서로 보냅니다. 중간 오류가 생기면 `done` 대신 `error`만 보냅니다. 제공자의 오류 원문이나 키는 전달하지 않습니다. 중간 텍스트는 검증 전입니다.
- 선택한 예산 항목과 전표를 설명하는 [회계 금액 대조](ai-amounts.md)는 별도 `/ai/finance` 경로를 사용합니다. 서버가 완성된 답변과 금액을 대조한 뒤 JSON으로 반환합니다.
- [규정 해석과 회의록 초안](ai-guidance.md)은 각각 `POST /api/v1/ai/interpret?term_id=…`에 `provider`, `question`을, `POST /api/v1/rooms/{room_id}/ai/minutes?term_id=…`에 `provider`, `meeting_id`, `revision`을 보냅니다. 같은 인증과 요청별 `Idempotency-Key`를 사용합니다. 서버가 근거 자료를 조회하고 결과를 검증한 뒤 JSON으로 반환합니다. 근거 부족은 `AI_NO_EVIDENCE`, 초안 형식 오류는 `AI_INVALID_DRAFT`로 표시합니다. 두 작업을 일반 `/ai/chat`으로 요청하면 거절합니다.
- 본문 오류는 400, 인증·권한 오류는 401·403, 중복 요청은 409, 한도 부족은 429, 사용할 수 없는 제공자는 503으로 응답합니다. 오류 코드는 `AI_PERSONAL_LIMIT`, `AI_MONTHLY_LIMIT`, `AI_DISABLED` 등입니다.

## 검사

```powershell
cargo test --locked -p server --lib cloud::
cargo test --locked -p server --test auth -- ai_proxy:: --ignored --test-threads=2
```

첫 명령은 로컬 HTTP 서버에서 각 제공자의 요청과 응답 형식을 확인합니다. 두 번째 명령은 [개발 전용 PostgreSQL 18](../README.md#개발용-데이터베이스)에 `TEST_DATABASE_URL`을 지정해 실행합니다. 실제 키, 과금, 학생회 자료 전송 없이 권한, 공동 결재, 월 한도, 동시 요청, 알림과 취소를 확인합니다.
