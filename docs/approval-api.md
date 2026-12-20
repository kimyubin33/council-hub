# 서류와 결재 대행 API

[결재 규칙](approval.md)과 [대행 규칙](delegation.md)을 [서버](../crates/server/src/auth/workspace/approval/mod.rs)와 [PostgreSQL](../crates/db/migrations/0004_approval.sql)에 연결했다. 서버를 시작하기 전에 프로젝트 폴더에서 `cargo run --locked -p db --bin migrate`로 기존 DB에 마이그레이션을 적용한다. 로컬 시험용 구성원은 [시험 자료 생성 안내](seed.md)를 따른다.

## 요청 방법

경로 앞에 `/api/v1`을 붙이고 [로그인](auth.md)으로 받은 토큰을 `Authorization: Bearer <token>`으로 전달한다. 목록과 신규 작성에는 `?term_id=<임기 UUID>`가 필요하다. 개별 서류나 대행 주소는 해당 항목에서 임기를 찾는다. 직접 지정한 임기가 일치하지 않으면 404다.

JSON 요청은 `Content-Type: application/json`을 사용한다. 서류·결재·회계의 저장 요청에는 `Idempotency-Key` 헤더가 하나 필요하다. 사전 점검은 키를 생략할 수 있다. 새 작업에는 새 키를 생성하고, 응답을 받지 못하면 보낸 키와 내용을 그대로 재사용한다. 데스크톱은 32자리 16진수를 사용한다.

| 요청 | 서버 처리 |
|---|---|
| 키 누락·공백·128자 초과·중복 헤더 | 400으로 거절한다. |
| 같은 조직·임기·사용자가 같은 키로 같은 동작·경로·JSON 본문을 재전송 | 로그인 세션이 달라도 권한 확인 후 처음 성공한 응답을 돌려준다. |
| 성공한 키를 같은 범위에서 다른 동작·경로·본문에 사용 | 409로 거절한다. 기존 결과는 유지한다. |
| 저장 도중 실패해 트랜잭션이 취소됨 | 처리 결과가 남지 않는다. 원인을 해소하고 다시 시도할 수 있다. |

[재전송 처리](../crates/server/src/auth/workspace/approval/replay.rs)는 임기 잠금을 얻은 뒤 별도 조회로 앞선 요청의 처리 결과를 확인한다. 재전송이면 결재·예산·전표 처리를 다시 실행하지 않는다. [처리 결과 테이블](../crates/db/migrations/0004_approval.sql)에는 요청의 해시와 짧은 응답을 보관한다. 견적서와 영수증 원본은 이 테이블에 복제하지 않는다. [동시 요청 검사](../crates/server/tests/cases/idempotency.rs)에서 두 로그인 세션과 같은 키를 사용하는 두 결재자의 동작을 각각 확인한다.

## 기획부장이 계획안을 올리는 예

1. `POST /documents?term_id=…`에 아래 본문을 보낸다. 예시 부서 ID는 시험 계정의 `GET /me?term_id=…` 응답에서 `member.department_id`로 교체한다.

```json
{
  "kind": "plan",
  "draft": {
    "title": "체육대회 운영 계획",
    "department_id": "019d0000-0000-7000-8000-000000000001",
    "body": "교내 강당에서 부서별 경기를 진행합니다."
  }
}
```

2. 응답의 `id`가 서류 ID다. `POST /documents/{id}/precheck`를 호출해 `ready`와 누락 항목 `missing`을 확인한다. `POST /documents/{id}/submit`에 최근 저장 응답의 `{"revision":1}`을 보낸다. 서버가 필수 항목과 부서 권한을 다시 검사한다.
3. 학회장과 부학회장은 각각 자기 계정으로 `GET /documents?term_id=…`를 조회한다. 검토할 서류의 `target`을 사용해 아래와 같이 `POST /documents/{id}/approve`를 호출한다. 한 명만 승인하면 `InReview`, 두 명 모두 승인하면 `Approved`다.

```json
{
  "target": {
    "version": "019d0000-0000-7000-8000-000000000002",
    "round": 1
  }
}
```

4. 다른 부서의 구성원은 `GET /records/{version}`에서 같은 제출본의 제목과 본문을 읽을 수 있다. 여기서 `version`은 위 응답의 제출본 UUID다. 서류 ID는 여러 제출본을 묶는다. 같은 서류를 다시 제출해도 기존 공식 기록 링크가 유지된다.

## 서류 작성과 검토

| 경로 | 입력과 결과 |
|---|---|
| `GET /documents?term_id=…` | 내 초안, 올린 서류와 검토 대상. 작성자 이름과 부서, 제출 시각 및 두 결재 자리의 상태를 포함한다. `pending_as`는 일반 결재 자격이고 `delegation_id`와 `delegate_for`가 있으면 그 직책의 대행 자격으로 검토할 수 있다. |
| `GET /documents/{id}` | 제출본별 검토 회차, 결재자·시각·사유와 조회 가능한 의견. `names`는 서명자와 부서 교정자의 이름을 사용자 ID별로 담는다. 의견의 `author_name`은 의견을 쓴 사람이다. 초안은 작성자만 열 수 있다. |
| `POST /documents?term_id=…` | 종류 `kind`와 초안 `draft`. 기획서 `plan`, 공문 `letter`, 기타 일반 서류 `other`를 지원한다. |
| `PATCH /documents/{id}` | 작성자가 현재 `revision`과 수정할 `title`, `body`, `department_id`를 보낸다. 이미 제출했거나 다른 기기에서 편집해 번호가 바뀌면 409다. |
| `POST /documents/{id}/precheck` | 저장된 초안으로 제출 조건을 확인한다. 제목 200자, 본문 20,000자 이내다. 학회장단은 공통 안건에 총무부를 지정하고 부장은 본인 부서로만 올린다. |
| `POST /documents/{id}/submit` | 현재 `revision`이 필요하다. 최초 제출과 재제출 모두 새 제출본과 빈 결재 두 자리를 만든다. |
| `POST /documents/{id}/comments` | `target`과 1~4,000자의 `body`. 검토 중 작성자와 해당 검토자가 의견을 남긴다. 작성자와 감사는 전체 회차, 검토자는 현재 회차의 의견을 읽는다. |
| `POST /documents/{id}/approve` | `target`을 전달한다. 대행 서명일 때만 `delegation_id`를 함께 보낸다. |
| `POST /documents/{id}/reject` | 승인과 같은 필드에 `reason`을 추가한다. 공백을 정리한 사유가 최소 10자여야 한다. |
| `PATCH /documents/{id}/department` | `target`과 새 `department_id`를 전달한다. 학회장단 제출 건의 다른 학회장단이 본인 결정 전에 할 수 있다. 제출본은 유지하고 새 검토 회차에서 다시 승인받는다. |
| `POST /documents/{id}/revise` | 작성자가 반려된 제출본의 `target` 값 자체를 본문으로 보낸다. 예를 들어 `{"version":"<제출본 UUID>","round":1}`이다. 응답의 `revision`으로 초안을 수정한다. |

`revision`은 초안 저장 충돌을 방지하는 번호다. 제출 순서 `number`와 검토 회차 `round`는 별도로 관리한다. 과거 검토 요청, 중복 서명, 종료된 대행은 409로 거절한다. 권한이 없으면 403, 조회할 수 없는 비공개 서류와 다른 조직의 직접 링크는 404다. [공식 기록](access.md)에는 검토 의견, 초안, 표결 정보가 들어가지 않는다.

## 대행 지정과 복귀

`GET /delegations?term_id=…`은 현재 명단의 총무부장 후보 `candidates`, 무응답 동의를 시작할 수 있는 요청 `eligible_requests`, 대행 이력 `delegations`, 서버 시각 `now`, 임기 종료 시각 `term_end`를 제공한다. 시각은 UTC 기준 유닉스 초다. 개별 동의자 명단은 공유하지 않는다.

| 경로 | 입력과 조건 |
|---|---|
| `POST /delegations?term_id=…` | 본인의 사전 지정은 `mode`를 `schedule`로 하고 총무부장의 사용자 ID `delegate`와 `ends_at`을 넣는다. `starts_at` 생략 시 즉시 시작한다. 임기 종료를 넘기거나 다른 대행과 겹칠 수 없다. |
| `POST /delegations?term_id=…` | 무응답 제안은 `mode`를 `propose`로 하고 `eligible_requests`의 `absent`, `document_id`, `target`에 `delegate`, `ends_at`을 더한다. 제안 자체는 동의로 집계하지 않는다. |
| `POST /delegations/{id}/consent` | 빈 객체 `{}`. 남은 학회장단 한 명과 전체 부장 과반의 동의를 모두 받은 시점부터 대행을 시작한다. 후보는 본인 선임에 투표할 수 없다. |
| `POST /delegations/{id}/end` | 빈 객체 `{}`. 부재자 본인이 예약·동의 절차를 취소하거나 진행 중인 대행을 종료한다. |

부재자가 2단계 인증까지 완료하면 새 세션 발급과 진행 중인 대행·동의 절차 종료를 함께 저장한다. 비밀번호 입력, 인증번호 오류, 예약 시작 전 로그인은 대행을 종료하지 않는다. 대행 중에는 초대를 통한 역할 부여의 승인과 가입도 차단한다. 이전 서명의 원래 직책과 실제 처리자는 복귀 후에도 남는다.

## 저장과 검증

같은 임기의 결재·대행 변경과 복귀 처리는 DB 트랜잭션 잠금으로 순서를 정한다. 변경 대상 서류를 잠근 뒤 현재 명단·이해관계·버전·회차·결정 여부를 확인한다. 제출본·결재 단계·감사 이력·재전송 응답과 [결재 알림](notifications.md)을 함께 저장한다. 공식 기록은 제출본을 직접 조회한다. 본문을 별도 목록에 복사하지 않는다.

[통합 테스트](../crates/server/tests/cases/approval.rs)는 시험 DB의 독립 스키마마다 가상 계정을 만든다. 전용 PostgreSQL 18의 `TEST_DATABASE_URL`을 설정한 뒤 실행한다.

```powershell
cargo test --locked -p server --test auth approval:: -- --ignored --test-threads=2
```

관리자는 [설정 변경 요청](settings.md)을 `POST /settings/changes?term_id=…`로 제출한다. 일반 서류에 설정 항목을 적어 승인해도 운영 값은 바뀌지 않는다. 설정 변경 서류는 서버에서 생성하며 학회장과 부학회장이 직접 승인해야 적용된다.

[예산안](budgets.md)과 [지출 결의서](expenses.md)는 전용 경로에서 검증하고 공동 결재에 제출한다. 결의서에는 버전별로 견적서 한 개를 첨부할 수 있다. [정산](receipts.md) 때 분실 사유서와 초과분 추가 결재도 전용 경로에서 생성하며 일반 서류처럼 임의 수정할 수 없다. 일반 서류의 파일 첨부, 확정 회의록과 AI 의견은 후속 단계에서 연결한다. 지출 작성자의 이해관계 신고는 제출본에 기록한다. 결재자 제외는 DB의 `document_conflicts`에 등록된 계정으로 검사하며 자유 서술에서 계정을 추정하지 않는다. 대행 시작·만료는 서버의 분 단위 작업과 결재·대행 요청, 관련 로그인에서 적용하고 실제 효력 시각을 감사 기록에 남긴다. 광장 공지는 아직 발송하지 않는다.
