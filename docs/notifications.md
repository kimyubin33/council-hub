# 결재 알림

로그인한 임기의 **종 아이콘**을 누르면 오른쪽에 내 알림이 열린다. 숫자는 미확인 결재 알림, [일정 알림](calendar.md)과 [읽지 않은 대화](chat.md) 건수를 합산한다. 일정 알림을 누르면 해당 회차를 열고 확인한 것으로 표시한다. 방 이름을 누르면 대화로 이동한다. 결재 알림을 누르면 읽음으로 표시하고 해당 서류의 최신 상태를 연다. 보존용 묶음 알림을 누르면 마감 화면에서 다운로드를 시작한다. 작성 중인 내용이 있으면 이동 전에 경고가 나온다. 체험 모드의 알림은 가상 자료다.

[내 설정](hub.md)에서 알림 종류와 방해 금지 시간을 정한다. 필수 항목인 결재 요청과 대행 알림은 끌 수 없다. 종 아이콘에는 기한이 다가온 할 일·촬영, 원본 확인 대기, 대행 시작·종료도 표시한다.

![두 건의 결재 요청과 종료된 요청](screenshots/notifications.png)

## 수신 기준

| 시점 | 받는 사람 | 동작 |
|---|---|---|
| 제출·재제출 | 현재 결재할 수 있는 사람 | 제출본과 검토 회차별로 요청을 한 번씩 받는다. 같은 부서의 두 부장이 한 자리를 맡으면 둘 다 받고, 한 사람이 결정하면 해당 자리의 두 요청이 종료된다. |
| 담당 부서 교정 | 새 회차의 결재자 | 예전 요청은 종료된다. 새 회차부터 다시 72시간을 센다. |
| 대행 시작·종료 | 그 시점에 결재 권한이 있는 사람 | 대행자와 복귀한 본인의 자격을 다시 검사한다. 자기 결재와 이해관계, 중복 서명 금지는 결재함과 동일하다. |
| 72시간 무응답 | 아직 결정할 수 있는 사람 | 회차가 시작된 때부터 72시간이 지나면 한 번 더 알린다. 읽음이나 검토 의견은 결정에 포함되지 않는다. 7일 경과 뒤 대행 동의 절차는 별개다. |
| 최종 통과·반려 | 서류 작성자 | 첫 승인만으로 통과 알림이 가지 않는다. 반려 사유는 서류에서 확인한다. |
| 월 마감 완료 | 학회장·부학회장·두 총무부장 | [마감된 달의 보존용 ZIP](closing.md)을 내려받는다. 다운로드 시에도 권한을 검사한다. |

종료된 요청은 목록에 남고 읽지 않은 수에서 제외된다. 새로 온 요청은 앱 안에 4초 동안 표시되며 입력 중인 서류는 그대로 유지된다. 공식 기록을 읽을 수 있는 다른 부장에게는 그 권한만으로 결재 알림이 가지 않는다. 운영자, 감사, 마감한 임기에는 결재 알림 패널을 제공하지 않는다.

## 서버 운영

기존 시험 DB는 서버를 시작하기 전에 프로젝트 폴더에서 `cargo run --locked -p db --bin migrate`로 [알림 테이블](../crates/db/migrations/0005_notifications.sql)을 추가한다. [임시 시험 실행](seed.md)에서는 이 절차가 자동으로 진행된다.

- [서버](../crates/server/src/main.rs)는 시작 직후와 60초마다 현재 임기를 확인한다. 실행 중단으로 놓친 건은 재시작 후 다시 검사한다. 대행 예약과 만료도 함께 적용한다. 마이그레이션 전 제출된 진행 중 서류도 검사한다. 지난 통과·반려 결과를 소급 발송하지 않는다.
- [결재 처리](../crates/server/src/auth/workspace/approval/notifications.rs)는 결정과 알림을 한 트랜잭션에 저장한다. 회차·수신자·종류의 조합이 고유하며, [갱신 쿼리](../crates/server/src/auth/workspace/approval/reconcile.sql)는 자격이 끝난 요청을 종료한다.
- [WebSocket](../crates/server/src/auth/workspace/approval/socket.rs)은 연결마다 300밀리초 간격으로 세션·소속, 해당 수신자의 결재 알림과 접근 가능한 방의 대화 변경을 확인한다. 새 대화와 읽음 갱신은 `chat.updated`로 알린다. 대기하는 동안 DB 연결을 계속 점유하지 않는다. 연결 유지 신호는 세션 사용 시각을 연장하지 않는다.
- [앱](../apps/desktop/src-tauri/src/session/notifications.rs)은 HTTPS 서버에 WSS로 연결한다. HTTP와 WS는 로컬 시험 주소에서만 쓴다. 프록시를 사용할 때는 `/ws`의 WebSocket 업그레이드를 허용한다. 인증 토큰은 네이티브 코드에서 요청 헤더로만 전달한다.
- 연결이 끊기면 앱에서 최대 30초 간격까지 대기 시간을 늘리며 재시도한다. 목록을 다시 조회해 빠진 알림을 복구한다. 로그아웃하거나 임기를 바꾸면 이전 구독과 화면의 목록을 지운다. [알림 캐릭터 창](notifier.md)이 중요한 알림을 모아서 표시한다. [Android 푸시](android-push.md)는 기기 연결 후 아직 읽지 않은 알림을 묶어 보낸다.

## API

세 경로 모두 인증 헤더와 `term_id`가 필요하다. 임기와 계정을 서버가 확인한다.

| 요청 | 결과 |
|---|---|
| `GET /api/v1/notifications?term_id=…` | 새 알림부터 정렬한 `notifications`와 읽지 않은 수 `unread`. 각 항목은 `id`, `document_id`, `title`, `number`, `round`, `kind`, `created_at`(Unix 초), `read`, `resolved`를 포함한다. |
| `PATCH /api/v1/notifications/{id}/read?term_id=…` | 내 알림을 읽음으로 표시한다. 본문과 중복 방지 키는 필요 없다. 반복 호출해도 첫 읽음 시각을 유지한다. 타인의 알림은 404다. |
| `GET /ws?term_id=…` | WebSocket으로 업그레이드한다. 첫 연결 시 `notification.sync`, 변경 시 `notification.created` 또는 `notification.updated`를 `event` 필드에 담아 보낸다. 여러 변경이 한 신호에 묶일 수 있으므로 신호마다 목록 API로 확인한다. |

알림 종류는 `requested`, `reminder`, `approved`, `rejected`, `archive`다. WebSocket 신호에는 제목, 본문, 의견, 반려 사유가 들어가지 않는다.

[서버 통합 테스트](../crates/server/tests/cases/notifications.rs)는 임시 PostgreSQL 18의 `TEST_DATABASE_URL`을 설정한 환경에서 실행한다.

```powershell
cargo test --locked -p server --test auth approval::notifications:: -- --ignored --test-threads=2
```
