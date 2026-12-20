# 방 파일 관리

로그인한 뒤 **방 → 참여 중인 방 → 파일**을 연다. [방 권한](access.md)이 파일에도 적용된다. 예를 들어 기획부장은 공식 기록에서 홍보부 서류를 읽을 수 있지만, 그 권한만으로 홍보부 방의 파일을 검색하거나 내려받을 수 없다. 학회장과 부학회장은 회계실 파일을 읽을 수 있고 총무부장이 해당 방에 올린다.

![기획부 방의 파일 목록과 이전 버전 복구 기록](screenshots/files-list.png)

## 폴더와 파일

1. **새 폴더**에 이름을 입력한다. 폴더를 누르면 안으로 들어가고 위쪽 경로에서 상위 폴더로 돌아간다.
2. **올리기**를 누르거나 파일 한 개를 창으로 끌어 놓는다. 현재 폴더에 같은 이름이 있으면 [새 버전 확인](screenshots/files-confirm.png) 창이 열린다. 취소하면 기존 버전은 그대로 유지된다.
3. 현재 폴더에서 이름을 검색하거나 이름순·최신순·크기순으로 정렬한다. 정렬 옆 단추로 [격자 보기](screenshots/files-grid.png)와 [목록 보기](screenshots/files-small.png)를 전환한다.
4. 파일을 선택하면 오른쪽 패널에서 버전별 작성자, 수정일, 용량과 원본 해시를 확인할 수 있다. [PDF](screenshots/files-pdf.png), JPG·PNG·GIF·WebP와 UTF-8 텍스트(TXT·MD·CSV·JSON·LOG)를 미리 볼 수 있다. 텍스트는 앞 20,000자를 표시한다. 16MB를 넘는 파일은 **미리보기 열기**를 누르면 읽는다. PDF는 앱에 내장된 브라우저의 PDF 표시 기능을 사용한다.
5. **내려받기**는 선택한 버전의 원본을 저장한다. 한글·오피스 문서는 내려받은 뒤 전용 프로그램으로 연다. 시험 계정의 기존 예시 파일은 이름만 있고 원본이 없으므로 같은 이름으로 올려 첫 버전을 만들 수 있다.

## 버전과 서류 연결

- **버전 기록**에서 이전 항목을 선택한 뒤 **이 버전으로 복구**를 누른다. 예를 들어 v2에서 v1을 복구하면 v1과 v2를 보존하고 v1의 원본을 참조하는 v3을 만든다. 복구로 용량이 추가되지 않는다.
- **선택한 버전 연결**에서 제출된 일반 서류나 지출 결의서를 고른다. 부서 방에서는 해당 부서의 제출본만 선택할 수 있다. 연결 가능한 제출본이 없으면 버튼이 표시되지 않는다. 연결 시점의 제출본과 파일 버전을 함께 저장한다. 나중에 v4를 올려도 v3에 대한 연결과 SHA-256 해시는 그대로다.
- **지출에 연결한 파일은 삭제할 수 없다.** 연결할 버전을 먼저 확인한다. 연결은 참고 자료와 증빙을 보존하는 기능이다. [영수증 등록, 원본 제출과 확인, 정산](receipts.md)은 기존 절차로 진행한다.
- 다른 사람이 먼저 파일을 바꾸면 저장을 중단한다. 방을 새로고침하고 최신 버전을 확인한다. 응답을 받지 못한 경우 같은 창에서 **다시 시도**를 누르면 같은 요청 키와 본문을 재사용한다.

## 휴지통

**휴지통으로 이동**을 누른 뒤 확인하면 기본 30일 동안 [휴지통](screenshots/files-trash.png)에 보관한다. 이 기간에는 일반 목록·검색·내려받기에서 제외된다. **원래 위치로 복원**을 누르면 버전과 연결 정보도 돌아온다. 같은 이름을 가진 새 항목이 있으면 덮어쓰기를 막는다. 폴더는 하위 항목이 모두 사라진 뒤 삭제할 수 있다. 휴지통에서 복원 대기 중인 하위 항목도 포함한다.

만료 시각이 지나면 복원할 수 없다. 서버는 시작할 때와 이후 10분마다 만료된 항목을 정리한다. 삭제할 원본 목록을 DB에 보관하며 저장소 연결이 실패하면 다음 점검 때 재시도한다. 전체 사용량은 학생회 조직의 모든 임기, 이전 버전, 휴지통의 원본을 포함한다.

## 서버 설정

[마이그레이션 0015](../crates/db/migrations/0015_files.sql)를 적용하고 기존 서버 실행 계정에도 [권한 스크립트](../scripts/grant-journal.sql)를 다시 적용한다. DB와 파일 저장소를 함께 백업한다. 서버 실행 환경에 [설정값](../.env.example)을 지정하고 재시작한다.

| 환경 변수 | 기본값 | 용도 |
|---|---|---|
| `COUNCIL_FILE_BACKEND` | `local` | 로컬 디스크는 `local`, S3 호환 저장소는 `s3` |
| `COUNCIL_FILE_DIR` | `data/files` | 로컬 원본 폴더. 실행 위치에 따라 달라지므로 운영 서버에는 쓰기 가능한 절대 경로를 권장한다. |
| `COUNCIL_FILE_MAX_MB` | 100 | 개별 파일 한도, 1~100 |
| `COUNCIL_FILE_QUOTA_MB` | 10240 | 조직 전체 용량. 기본 10GB이며 1MB는 1,048,576바이트로 계산한다. |
| `COUNCIL_FILE_TRASH_DAYS` | 30 | 이후 휴지통으로 옮길 항목의 보관 일수, 1~3650 |

S3는 비공개 버킷을 준비하고 `COUNCIL_S3_ENDPOINT`에 HTTPS 주소, `COUNCIL_S3_REGION`과 `COUNCIL_S3_BUCKET`에 리전과 버킷 이름을 지정한다. `COUNCIL_S3_ACCESS_KEY_ID`와 `COUNCIL_S3_SECRET_ACCESS_KEY`는 서버에서만 설정한다. 경로 방식의 버킷 주소를 사용한다. 로컬 시험 서버에 한해 `http://127.0.0.1:포트`를 사용할 수 있다.

저장소를 바꿀 때는 쓰기와 정리 작업을 중지하고 `council/{조직 UUID}/{원본 UUID}` 경로를 유지해 원본을 복사한다. 설정 변경만으로 원본이 복사되지 않는다. 복사한 원본을 `file_versions`의 크기와 해시로 대조한 뒤 전환한다. DB와 저장소는 별개이므로 업로드 직후 서버가 강제 종료되면 DB에 등록되지 않은 원본이 남을 수 있다. 이 경우 백업과 DB를 함께 대조한다.

## API와 검사

모든 경로 앞에 `/api/v1`을 붙인다. [세션과 방 권한](access.md)을 확인한 뒤 [변경 요청 키](approval-api.md)를 처리한다. [서버](../crates/server/src/auth/workspace/files.rs)가 저장소를 직접 읽고 원본 해시와 크기를 다시 확인한다. [데스크톱](../apps/desktop/src-tauri/src/session/files.rs)은 임기와 방을 지정하며 저장소 주소나 키를 받지 않는다.

| API | 요청과 응답 |
|---|---|
| `GET /rooms/{room_id}/files` | 일반 목록, 휴지통, 작성 가능 여부, 용량과 보관 일수 |
| `POST /rooms/{room_id}/folders` | 폴더 이름 `name`과 상위 폴더 `parent`. 최상위 경로는 `null` |
| `POST /rooms/{room_id}/files` | `name`, `parent`, Base64 원본 `data`. 새 버전은 기존 항목 ID `existing`과 현재 `revision`도 지정 |
| `GET /files/{id}`, `GET /files/{id}/versions` | 항목 정보, 버전별 해시, 서류 연결과 연결 가능한 제출본 |
| `GET /files/{id}/versions/{version_id}` | 검증한 버전의 이름과 Base64 원본 |
| `POST /files/{id}/links` | `revision`, 파일 버전 UUID `version`, 제출본 UUID `document` |
| `DELETE /files/{id}` | `revision`을 보내 휴지통으로 이동 |
| `POST /files/{id}/restore` | 휴지통 복원에는 `revision`, 이전 버전 복구에는 `version`도 지정 |

[저장소 검사](../crates/server/tests/storage.rs)는 임시 디스크와 로컬 S3 시험 서버를 사용한다. [화면 검사](../ui-app/src/files.rs)는 검색·격자·휴지통의 분리와 권한별 버튼을 확인한다. 마지막 [통합 검사](../crates/server/tests/cases/files.rs)에는 개발 전용 PostgreSQL 18의 `TEST_DATABASE_URL`이 필요하다.

```powershell
cargo test --locked -p server --test storage
cargo test --locked -p ui-app files::
cargo test --locked -p server --test auth expenses::files:: -- --ignored --test-threads=2
```
