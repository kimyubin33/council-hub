# 개발 현황

2026년 12월 23일 기준으로 [Windows 데스크톱 앱](../apps/desktop/README.md)에서 시험 서버에 로그인해 임기별 방과 공식 기록을 조회할 수 있다. [로그인](screenshots/login.png) · [체험용 현황](screenshots/home.png) · [기획부 방](screenshots/rooms.png) · [홍보부 공식 서류](screenshots/records.png) 화면은 가상 자료로 촬영했다.

## 12월 24일 · 배포 페이지와 Google 로그인 3차

[Windows 다운로드 페이지](https://kimyubin33.github.io/council-hub/)에서 GitHub 로그인 없이 alpha.3 설치 파일과 무설치 ZIP을 받을 수 있다. GitHub Pages에서 프로젝트가 직접 제공한다.

개발 소스에서 [기존 부장 계정 연결과 Google 로그인](google-login.md), [학회장·부학회장 개인별 코드 발급과 첫 등록](officer-enrollment.md), [팀원 가입 신청과 심사](team-join.md)를 시험할 수 있다. 학회장 또는 부학회장 한 명이 승인하면 가입이 확정된다. 모의 Google 인증과 임시 PostgreSQL로 확인했다. 실제 Google 계정 시험과 [기존 계정·구버전 전환 검증](design/google-join.md)이 남아 있다. 공개판에는 이 변경이 포함되지 않는다.

## 7-2 Windows 업데이트

Windows x64 [alpha.3](https://github.com/kimyubin33/council-hub/releases/tag/v0.1.0-alpha.3)에서 처음 실행할 때 서버 설정과 버전 정보가 표시되지 않던 문제를 수정했다. [배포 검사](updates.md)에서 실제 설치와 제거, 무설치 실행, 체험 홈, 도움말의 버전과 업데이트 단추를 확인했다. 임시 PostgreSQL과 로컬 시험 서버로 배포용 실행 파일의 로그인과 로그아웃을 확인했다. Windows 게시자 인증서가 없어 시험판으로 공개한다. 정식 자동 배포는 보류한다.

alpha.2부터 Windows x64 설치형에서 [정식 버전 자동 업데이트](updates.md)를 지원한다. 시작할 때와 실행 중 6시간마다 확인하고 다음 실행 때 설치한다. Windows 설치 파일과 버전에 대한 서명 검증, 손상된 캐시 거부, 도움말 상태 표시를 시험했다. 정식 버전 간 실제 업그레이드, macOS·Android 배포, 서버의 최소 지원 버전 적용과 새 PC 로그인 검증은 남아 있다.

## 6단계 모바일

6-4c에서 [결재·촬영 시험](seed.md#지출-결재와-영수증-촬영-시험)을 추가했다. API 37 에뮬레이터의 가상 카메라로 모의 영수증을 촬영했다. 모서리가 잘리면 재촬영 안내가 나왔고, 정상 촬영 후에는 승인된 생수 지출만 선택할 수 있었다. 임시 서버에서 [증빙 번호](screenshots/android-trial-receipt.png)를 발급받아 [정산 내역](screenshots/android-trial-settlement.png)과 원본 파일을 다시 확인했다.

임시 PostgreSQL에서 지출·알림·시험 자료 통합 검사 37개가 통과했다. 시험 자료 준비용 로그인 세션이 모두 종료됐고, 수건 지출은 두 결재자 모두 미결 상태로 남았다. 이번 시험은 가상 자료를 사용했다. 실제 기기에서 푸시 수신과 잠금 인증, 촬영 등록을 이어서 확인하는 절차가 남아 있다.

6-4b에서 [Android USB 시험](seed.md#android에서-usb로-시험하기)을 추가했다. API 37 에뮬레이터에 별도 ARM64 앱을 설치해 PC의 임시 서버와 PostgreSQL에 연결했다. 기획부장으로 로그인하고 실시간 알림 연결을 확인했다. [대화방 목록](screenshots/android-usb-rooms.png)에는 전체 광장과 기획부만 보였고 [공식 기록](screenshots/android-usb-records.png)에서는 [홍보부 계획안](screenshots/android-usb-pr.png)도 읽을 수 있었다. 로그아웃 후 시험 서버, USB 전달 경로와 임시 DB가 정리된 것을 확인했다.

6-4a에서 [실기기 사전 점검](android-push.md#실기기-사전-점검)을 추가했다. 시험 서버의 준비 응답과 앱 설정, 기기 사양, 빌드한 파일과 설치본의 일치 여부를 확인한다. 일반 앱은 Firebase 설정과 연결된 실기기가 없어 **준비 필요**로 표시된다.

임시 PostgreSQL에서 지출·알림 통합 테스트 34개가 통과했다. [모바일 업무 흐름 검사](../crates/server/tests/cases/android.rs)에서 결재 알림 대상, 두 번째 승인 후 예산 예약, 영수증 중복 등록 방지와 원본 대조, 로그아웃 이후 발송 차단을 확인했다. FCM 발송과 카메라 입력은 모의 자료로 시험했다.

6-4에서 [Android 푸시와 기기 인증](android-push.md)을 구현했다. FCM HTTP v1 발송과 기기 등록, 임기·권한·수신 설정·방해 금지 검사, 재시도와 중복 발송 방지를 연결했다. Android는 승인 요청마다 운영체제 본인 확인을 거치며 확인 실패 시 전송하지 않는다. 체험 모드에서 [잠금 미설정](screenshots/android-unlock-required.png), [취소](screenshots/android-unlock-cancel.png), [기기 인증 성공](screenshots/android-unlock-verified.png)을 확인했다.

모바일 화면 테스트 71개, 데스크톱 화면 테스트 64개와 데스크톱 앱 테스트 45개가 통과했다. 임시 PostgreSQL과 모의 발송기로 알림 통합 검사 4개를 통과했다. API 37 에뮬레이터에서 초기 화면의 입력 지연이 발생해 모바일 배경 필터를 줄였다. 변경 후 앱을 완전히 종료하고 두 번 다시 실행해 새 응답 지연 없이 체험 홈 진입을 확인했고 PIN 인증도 다시 통과했다.

**6단계 실기기 통과 검사는 남아 있다.** USB 시험용 APK는 실행할 때 만든 임시 서버에만 연결되고 FCM 발송은 꺼져 있다. 실제 FCM 수신과 지문·얼굴 등 생체 인증, 로그인부터 영수증 등록까지의 연결 검사는 [실기기 절차](android-push.md#실제-기기-통과-검사)에 따라 진행한다. 정식 배포와 버전 태그는 보류했다.

6-3에서 [Android 영수증 촬영과 등록](../apps/mobile/README.md#영수증-촬영과-등록)을 추가했다. 휴대전화에서 테두리와 글씨를 검사하고 [자동으로 자른 화면](screenshots/android-crop.png)과 [촬영 원본](screenshots/android-original.png)을 보여 준다. 본인이 올려 승인된 지출을 선택하고 사용일·상호·금액을 직접 대조하면 원본을 등록하고 서버가 발급한 증빙 번호를 표시한다.

Android API 37 에뮬레이터에 ARM64 디버그 APK를 설치했다. 카메라 권한 요청, 안내선, 가상 카메라 촬영과 [재촬영 안내](screenshots/android-retake.png)를 확인했다. 예시 영수증으로 [지출 선택](screenshots/android-expense.png), [입력값 대조](screenshots/android-check.png), [모의 증빙 번호](screenshots/android-evidence.png)까지 시험했다. 브라우저에서 모의 서버로 등록 권한과 정산 상태 재확인, 전송 전후의 사진 바이트 일치, 재시도 시 요청 번호 재사용을 검사했다. 모바일 화면 테스트 71개와 데스크톱 화면 테스트 64개, 임시 PostgreSQL에서 지출·증빙·장부 관련 서버 통합 테스트 29개를 통과했다. 실제 휴대전화로 실물 영수증을 촬영해 시험 서버에 등록하는 검증은 남아 있다.

6-2에서 [Android 하단 탭 다섯 개와 사용 안내](../apps/mobile/README.md)를 추가했다. 에뮬레이터에서 체험 계정으로 [홈](screenshots/android-home.png), [결재 상세](screenshots/android-review.png), [방 목록](screenshots/android-rooms.png)과 [대화](screenshots/android-chat.png), [일정](screenshots/android-calendar.png), [더보기](screenshots/android-more.png)를 확인했다. 날짜를 선택하고 키보드로 입력한 체험 일정을 추가해 날짜의 점과 목록이 함께 갱신되는 것을 확인했다.

규율 검색 결과에서 해당 장과 조항으로 이동하는 검사를 추가했다. 모바일 화면 테스트 66개와 데스크톱 화면 테스트 64개가 통과했다. 브라우저에서 320~760픽셀 너비의 탭 전환을 시험했다. 모의 서버로 방 선택 전 대화 조회 차단, 읽기 전용 방의 입력창 제외, 메시지 전송, 일정 저장 요청, 반려 사유 길이 검사와 모바일 승인 비활성화를 확인했다. 실제 기기와 시험 서버 계정은 사용하지 않았다.

6-1에서 [Android 개발판 빌드](../apps/mobile/README.md)를 구성했다. ARM64 디버그 APK의 서명과 앱 식별자를 검증하고, 의존성 목록과 화면 파일, APK 안의 네이티브 라이브러리에서 자체 AI가 제외됐는지 검사했다. Android API 37 에뮬레이터에 설치해 [한국어 로그인 화면](screenshots/android-login.png)과 도움말을 확인했다. 모바일 화면 테스트 62개, 데스크톱 화면 테스트 63개, Windows 데스크톱 일반 테스트 45개가 통과했다.

6-1 APK는 서버 설정 없이 만들었으므로 가상 계정으로만 체험할 수 있다. 실제 기기와 시험 서버를 이용한 로그인 검증은 남아 있다.

## 5단계 AI

5-8에서 [자체 AI 규율 찾기](ai-rule-finder.md)를 추가했다. [규율 질문 칸](screenshots/ai-rule-finder.png)과 [AI 도우미](screenshots/ai-rule-panel.png)에서 조항을 찾고 해당 장으로 이동할 수 있다. 후보 밖의 번호와 판 변경, 잘못된 수치, 요청 중단, 클라우드 한도 소진, 모델이 없는 환경을 확인했다. Windows 데스크톱 일반 테스트 45개, 화면 테스트 63개, Ollama 연동 모듈 테스트 12개, 임시 PostgreSQL 통합 테스트 93개가 통과했다. Windows 앱 실행과 WebView2 구동을 확인했다. 이번 규율 선택과 요약은 모의 응답으로 검증했고 실제 Gemma 4의 요약 품질은 추가 확인이 필요하다.

5-7에서 [회의록 초안과 규정 해석](ai-guidance.md)을 추가했다. [진행자 미리보기](screenshots/ai-minutes.png)에서 안건별 빈칸만 채우고 필요한 할 일을 고른다. [근거 조항 보기](screenshots/ai-rules.png)는 의결 전 초안과 시행판을 구분한다. 공식 회칙·재정 규정·학교 지침은 수령 후 학생회별 서버 폴더에 등록한다. Windows 데스크톱 일반 테스트 44개, 화면 테스트 61개, 임시 PostgreSQL 통합 테스트 93개가 통과했다. 모의 응답으로 게시 전 권한과 입력 보존, 개인별 표결 선택 제외, 없는 조항과 잘못된 인용 차단을 확인했다. 외부 모델 호출과 실제 자료 전송은 하지 않았다.

5-6에서 [AI 답변 금액 대조](ai-amounts.md)를 추가했다. [회계 화면 예시](screenshots/ai-amounts.png)에서 확인한 금액을 눌러 최신 원본을 볼 수 있다. Windows 데스크톱 일반 테스트 43개, 화면 테스트 59개, 임시 PostgreSQL 18 통합 테스트 91개가 통과했다. 모의 응답에 1원 차이를 섞어 전체 답변 차단과 사용량 반영을 확인했다. 예산 열람권, 역분개 부호, 답변 표시 전 원본 변경, 최신 값 조회도 검사했다. 실제 모델을 호출하거나 실사용 자료를 전송하지 않았다.

5-5에서 일반 서류와 지출 결의서의 [규칙 검사와 AI 의견](ai-review.md)을 구분했다. [점검 화면](screenshots/review-advice.png)에서 누락 항목, 첨부 자료, 예산 항목 적합성에 대한 의견을 요청할 수 있다. Windows 데스크톱 일반 테스트 42개, 화면 테스트 58개, 임시 PostgreSQL 18의 통합 테스트 90개가 통과했다. 모의 응답으로 검토 중 취소와 수정, 클라우드 비활성화, 저장본 변경, 작성자·부서 권한과 잔액 보존을 확인했다. 유료 모델과 실사용 서류는 사용하지 않았다.

5-4 검증에서 Windows 데스크톱 일반 테스트 41개, 화면 테스트 55개, 임시 PostgreSQL 18의 인증·업무 통합 테스트 88개가 통과했다. 브라우저에서 모의 응답으로 방 전환, 자료 이동, 요청 중단, 한도 초과, 자체 AI 미설치와 사용 동의 여부를 확인했다. Windows 개발 빌드를 실행해 기본 창과 WebView2의 응답도 확인했다.

5-4에서 [AI 도우미](ai-panel.md)를 방과 전체 AI 화면에 연결했다. [예시 화면](screenshots/ai-panel.png)은 가상 계정과 모의 응답으로 확인했다. 현재 임기의 읽기 권한을 서버에서 검사하고 답변 표시 전에도 같은 방의 권한을 재확인한다. 부서가 다른 사용자의 공식 기록 열람과 방 자료 사용을 분리했다. 클라우드 실제 과금과 실사용 자료를 이용한 검증은 진행하지 않았다.

5-3에서 [데스크톱 자체 AI](local-ai.md)의 Ollama 연결과 설치 안내, 모델 선택과 받기·중단, 고정 예시 확인을 구현했다. [설정 화면](screenshots/local-ai.png)은 시험용 연결로 확인했다. [두 모델의 작업 7종 평가](decisions/local-model.md)에서는 결재자 판단 질문을 제한하고, 영수증은 원문을 대조하며 할 일은 원문 줄만 제시하도록 변경했다. 실사용 대화와 실제 영수증을 이용한 평가는 남아 있다.

5-2에서 [서버 프록시와 사용 한도](cloud-ai.md)를 구현했다. OpenAI·Anthropic·Google의 요청과 응답을 로컬 HTTP 서버에서 검사했다. 서버 환경 변수와 공동 결재가 모두 있어야 외부 호출이 가능하다. 기본값은 꺼짐이다. 실제 공급자 키, 외부 호출과 과금은 사용하지 않았다. 전송 전 숫자 가림은 긴 금액이나 날짜도 가릴 수 있고, 월 상한은 설정 단가에 따른 내부 추산액 기준이다.

5-1에서 [AI 공통 인터페이스와 사용량 기록](ai.md)을 구현했다. [16개 작업의 분담](../crates/ai/src/policy.rs), 응답 전달과 취소, 중복 호출 방지, 한국 시간 기준 학생회·개인별 클라우드 사용량을 검증했다. [0025 마이그레이션](../crates/db/migrations/0025_ai_usage.sql)에 질문과 답변 본문은 저장하지 않는다.

`cargo run --locked -p ai --example stream`으로 고정 예시를 실행할 수 있다.

## 4단계 대화·파일·일정

4-7에서 [알림 캐릭터 창](notifier.md)을 구현했다. 결재와 대행, 언급, 할 일·촬영·정산 기한과 원본 확인 요청을 표시한다. [기본](screenshots/notifier-normal.png), [기한 임박](screenshots/notifier-urgent.png), [통과](screenshots/notifier-joy.png), [캐릭터를 끈 묶음 카드](screenshots/notifier-card.png)를 확인할 수 있다. 일반 대화 본문은 별도 창에 보내지 않는다.

4-8d에서 [규율 제정과 개정](rules.md)을 구현했다. 가상 계정 8개로 로컬 서버와 Chrome 호출 어댑터를 이용해 [파일 미리보기](screenshots/rules-preview.png), 제정과 [시행판 열람](screenshots/rules-book.png), [조항별 변경 확인](screenshots/rules-change.png), [공고](screenshots/rules-history.png)와 [서명](screenshots/rules-signatures.png)을 확인했다. 예시 의결은 실제 학생회 규율에 효력을 미치지 않는다.

4-8c에서 [공동 과제·보고·결정과 긴급 조치](council.md)를 구현했다. 실제 로컬 서버와 호출 어댑터로 Chrome에서 가상 계정들을 사용해 [공동 과제 의견](screenshots/council-joint.png), [방별 결정](screenshots/council-decision.png), [외부 보고](screenshots/council-report.png), [단독 보고](screenshots/council-solo.png), [긴급 조치](screenshots/council-emergency.png), [부장 네 명의 회의 요구](screenshots/council-special.png)와 자동 상정을 확인했다.

4-8b에서 [정기 회의와 주간 점검](regular-meetings.md)을 구현했다. [일정 설정](screenshots/regular-setup.png), [점검 작성](screenshots/regular-weekly.png), [고정 안건과 개회 자료](screenshots/regular-agenda.png), [부장 우선 의견](screenshots/regular-opinions.png)과 [특별 표결](screenshots/regular-special.png)을 연결했다. 가상 계정과 실제 서버로 로컬 Chrome에서 호출 어댑터를 거쳐 확인했다.

4-8a에서 [업무 분담과 넘김](work-sharing.md)을 구현했다. [분담표](screenshots/work-overview.png)는 담당·부담당·학회장단 결재·회의 진행을 합산하고 시험 기간을 제외한다. [넘김 요청](screenshots/work-handoff.png)과 단계별 기한 초과, 재배정, 완료 후 무게 수정 이력을 연결했다. 로컬 Chrome에서 호출 어댑터를 거쳐 가상 계정 세 개와 실제 서버로 동작을 확인했다. 가상 참석자 7명의 회의에서 [업무를 입력](screenshots/work-meeting-edit.png)하고 [확정 회의록](screenshots/work-meeting-record.png)에 담당자·부담당자·무게와 표결 결과가 남는지 확인했다. [규율 검색](screenshots/work-search.png)과 원문 내보내기도 확인했다. 규율은 제공된 의결 전 초안이다.

4-6에서 [오프라인 열람과 기기 초안](offline.md)을 연결했다. 로컬 Chrome의 시험용 호출 어댑터로 데스크톱 명령, SQLite, 실제 서버와 임시 PostgreSQL 18을 연결했다. 시험 연결을 끊고 [공식 기록 본문](screenshots/offline-record.png), 방 대화와 파일 목록을 다시 열었다. 일반 서류를 [기기에 저장](screenshots/offline-draft.png)하고 [목록에서 복원](screenshots/offline-list.png)했다. [연결 복구](screenshots/offline-recovered.png)만으로는 서류가 전송되지 않았다. 서버가 초안을 저장한 직후 응답을 끊고 자동 재접속 뒤 다시 저장해도 문서는 한 건만 생성됐다. 조회 결과와 기기 초안은 로그인한 임기에서만 유지하며 로그아웃, 임기 변경, 앱 종료 시 사라진다.

4-5에서 [현황판과 내 설정](hub.md)을 연결했다. 로컬 Chrome에서 시험용 호출 어댑터로 최적화된 Wasm과 실제 서버·PostgreSQL 18을 연결해 [현황판](screenshots/hub-home.png), [기한별 할 일](screenshots/hub-tasks.png), [통합 검색](screenshots/hub-search.png), [기기와 알림 설정](screenshots/hub-profile.png), [감사 로그](screenshots/hub-audit.png)를 확인했다. 가상 계정으로 초대 요청과 두 임원의 승인, 감사 로그 필터와 CSV 다운로드를 검사했다. 기존 역할 변경·회수, 부서·임기·계정 과목 편집과 서버 주소 변경은 남아 있다. 모바일 푸시, 캐릭터와 자체 AI는 개인 설정값을 저장한다.

4-4에서 [일정과 마감](calendar.md)을 구현했다. 시험용 기획부장 계정으로 [월 달력](screenshots/calendar-month.png), [날짜별 목록](screenshots/calendar-list.png), [빠른 추가](screenshots/calendar-quick.png), [반복 일정 작성](screenshots/calendar-form.png), [알림](screenshots/calendar-alert.png)과 [작은 창](screenshots/calendar-small.png)을 확인했다. 로컬 Chrome에서 최적화한 Wasm 화면과 시험용 호출 어댑터를 통해 실제 서버·PostgreSQL 18에 연결했다. 날짜 범위 선택과 이동, 일정 수정·삭제, 더보기, 서류 열기, ICS 파일 저장과 구독 해지를 검사했다. 외부 달력 서비스에는 연결하지 않았다.

4-3에서 [회의 모드와 표결](meetings.md)을 구현했다. 가상 계정 7개 중 학회장과 기획부장은 같은 PC의 Chrome 창 두 개로, 다른 다섯 명은 시험 API로 참여했다. [안건 진행과 발언 정정](screenshots/meeting-live.png), [무기명 투표 결과](screenshots/meeting-result.png), [참석자 확인](screenshots/meeting-confirm.png), [공식 기록 열람](screenshots/meeting-record.png)과 할 일 한 건 등록을 확인했다. 화면 검사는 시험용 호출 어댑터로 실제 서버와 PostgreSQL 18에 연결했다.

4-2에서 [방 대화](chat.md)를 구현했다. 한 PC에서 Chrome 창 두 개를 열고 최적화한 Wasm 화면을 시험용 호출 어댑터로 Axum, PostgreSQL 18, WebSocket에 연결했다. 기획부장과 학회장 가상 계정으로 [멘션·서류·파일 작성](screenshots/chat-compose.png), [알림에서 방 열기](screenshots/chat-alert.png), [답글](screenshots/chat-thread.png), [읽음·수정](screenshots/chat-main.png), 검색·삭제를 확인했다. 첨부를 내려받아 원본과 비교했다.

상대방이 답글을 보내도 작성 중인 본문과 커서 위치가 유지됐다. 창을 1,320×850에서 [1,100×720](screenshots/chat-small.png)으로 줄이면 답글이 닫히던 문제를 수정한 뒤 같은 시나리오를 다시 통과했다. 로컬 두 창에서 Enter를 누른 시점부터 상대 화면에 답글이 나타날 때까지 두 차례의 전체 시나리오에서 각각 55ms와 252ms가 걸렸다. 마지막에는 한글 조합 중 Enter 입력을 모의해 전송이 일어나지 않는 것도 확인했다. 서로 다른 두 PC의 네트워크와 Windows 앱 간 1초 이내 전달은 별도 실측이 필요하다.

[방 대화 검사](../crates/server/tests/cases/chat.rs)는 다른 부서의 대화 신호·첨부·언급 차단, 회계실의 읽기 전용 처리, 버전 고정, 답글과 삭제 후 검색을 확인한다. [마이그레이션 0016](../crates/db/migrations/0016_chat.sql)은 기존 대화에 순번을 부여한다. 서버 실행 계정에도 [방 대화 권한](../scripts/grant-journal.sql)을 반영한다.

4-1에서 [방 파일 관리](files.md)를 구현했다. 최적화한 Wasm 화면과 임시 PostgreSQL 18, 로컬 디스크를 사용해 가상 기획부장 계정으로 [폴더와 목록](screenshots/files-list.png), [격자 보기](screenshots/files-grid.png), 이름 검색, 정렬과 끌어 놓기를 확인했다. 같은 이름의 [새 버전](screenshots/files-confirm.png)을 올리고 v1을 v3으로 복구한 뒤 내려받은 내용이 v1과 일치했다. [PDF](screenshots/files-pdf.png), 이미지, 텍스트 미리보기, 제출한 계획안 연결, [휴지통 복원](screenshots/files-trash.png)과 [작은 창](screenshots/files-small.png)도 확인했다.

[파일 API 검사](../crates/server/tests/cases/files.rs)에서 다른 부서의 접근과 읽기 전용 회계실의 변경을 차단했다. 같은 버전에 대한 동시 갱신, 재전송, 원본 해시 불일치, 용량 초과, 지출 증빙 삭제 금지, 만료 뒤 원본 제거, 저장소 실패 후 재시도를 확인했다. [저장소 검사](../crates/server/tests/storage.rs)에서 S3는 로컬 시험 서버로 서명 헤더와 객체 경로, 전송·조회·삭제를 확인했다. 외부 서비스 계정과 운영 자료는 사용하지 않았다.

파일과 서류의 연결은 선택한 원본과 제출본을 고정한다. 영수증 등록이나 원본 확인으로 처리되지 않으며, 실제 지출 확정에는 [정산과 증빙 절차](receipts.md)가 필요하다.

## 3단계 회계

3-11의 [동시 요청 검사](../crates/server/tests/cases/idempotency.rs)에서 부장이 두 로그인 세션으로 같은 지출 결의서를 동시에 10번 제출했다. 최종 결재와 장부 확정도 각각 10번 요청했다. 각 단계의 모든 응답이 같았고 결의서, 예산 예약, 전표, 단계별 감사 이력이 한 건씩만 저장됐다. 예산 100,000원에서 60,000원을 예약하고 55,000원을 확정하자 가용액은 45,000원이었다. [재전송 처리](../crates/server/src/auth/workspace/approval/replay.rs)에서 같은 키의 다른 금액·경로, 로그아웃한 세션과 저장 실패도 검사했다.

최적화한 Wasm과 로컬 시험 서버를 연결한 브라우저 검사에서 서버에 결의서가 저장된 직후 첫 응답을 끊었다. [다시 시도](screenshots/expense-retry.png)를 누르자 같은 키와 본문으로 요청했다. 처음 제출한 문서가 열렸고 목록에는 한 건만 남았다.

3-10의 [장부 개시](opening.md)에서 [가상 엑셀 120건](examples/previous-ledger.xlsx)을 읽고 [미리보기](screenshots/opening-preview.png)에서 잔액을 확인했다. 최적화한 Wasm과 로컬 시험 서버를 연결해 학회장과 부학회장이 [개시 요청서](screenshots/opening-review.png)를 승인했다. 다른 부장은 [개시 기록](screenshots/opening-read.png)을 볼 수 있고, 개시 신청이나 결재 버튼은 표시되지 않았다. 기초 이월금을 포함한 121건의 무결성 검사가 정상이고 [기간별 결산](screenshots/opening-report.png)의 순증감 680,000원에 기초 잔액 200,000원을 더하면 최종 잔액 880,000원과 일치했다.

3-9의 [마감·결산](closing.md)에서 [점검표](screenshots/closing-desk.png)를 확인하고 두 결재자의 공동 승인을 거쳐 [월 마감](screenshots/closing-done.png)을 완료했다. 가상 거래 245,000원 지출과 전액 환불의 순지출은 0원이며 [결산 화면](screenshots/closing-report.png)과 [PDF](examples/settlement.pdf)·[엑셀](examples/settlement.xlsx)의 증빙은 1건이다. [공개용 요약](examples/public-summary.pdf)에는 집계만 남았다. 알림과 월별 기록에서 내려받은 ZIP이 동일하고 목록의 파일 13개가 SHA-256과 일치했다. 다른 부장은 결산서를 조회할 수 있지만 ZIP은 받을 수 없다. Chrome의 최적화된 Wasm, 시험용 연결 코드, 로컬 서버와 임시 DB를 사용했다.

3-8의 [통장 대조](bank.md)에서 [가상 CSV](examples/bank-statement.csv)의 [열 지정](screenshots/bank-preview.png)을 저장했다. 245,000원 출금과 환불이 자동 연결되고 [이자 1,800원](screenshots/bank-compare.png)이 미처리로 남았다. [수동 연결](screenshots/bank-manual.png)과 사유 기록 후에도 차액은 유지됐다. 같은 은행의 별도 XLSX 자료를 불러와 열 설정과 최신순 처리, 차액 0원을 확인했다. 다른 부장 계정에는 [월별 요약](screenshots/bank-public.png)만 표시됐다. Chrome에 최적화된 Wasm을 띄워 시험용 연결 코드로 로컬 서버와 임시 DB에서 검증했다. Windows 앱 빌드와 네이티브 요청 검사는 별도로 진행했다.

3-7에서 [장부 화면](ledger-screen.md)을 연결했다. 총무부장으로 [전표 상세](screenshots/ledger-detail.png)에서 결의서와 영수증을 열고 가상 지출 245,000원을 [전액 정정](screenshots/ledger-reverse.png)했다. 예산 잔액은 314,000원에서 559,000원으로 돌아왔다. [장부](screenshots/ledger-table.png)에서 두 전표의 무결성을 확인하고 내려받은 CSV와 엑셀의 36개 셀을 대조했다. 다른 부서 부장으로 [공식 기록에서 검색](screenshots/ledger-record.png)하고 회계실 링크·영수증 원본·정정 권한이 없는지 확인했다. 화면 시험은 Chrome에서 최적화한 Wasm을 시험용 연결 코드로 로컬 서버와 PostgreSQL에 연결했다. Windows 실행 파일과 네이티브 요청 경로는 따로 빌드·검사했다.

3-6에서 [정산과 증빙](receipts.md)을 연결했다. Windows OCR로 가상 영수증 사진의 상호·날짜·금액을 읽고 [정산 화면](screenshots/receipt-settle.png)에서 결의 금액 250,000원과 실제 금액 245,000원의 차액 사유를 제출했다. 다른 총무부장 계정으로 [원본을 대조](screenshots/receipt-review.png)하고 장부에 반영한 뒤 전체 예산 잔액이 309,000원에서 314,000원으로 바뀌었다. 표지와 색인을 PDF 두 장으로 출력했다. 네이티브 OCR과 요청 경로는 따로 검사했고 화면 시험은 최적화된 Wasm과 로컬 서버, PostgreSQL을 사용했다.

3-5에서 [지출 결의서 작성과 공동 결재](expenses.md)를 구현했다. [품목 표](screenshots/expense-items.png)에 생수와 간식을 입력해 250,000원으로 합산한 뒤, 두 결재자 계정으로 견적서를 내려받아 원본과 대조하고 승인했다. [예산 화면](screenshots/expense-hold.png)에서 해당 항목의 잔액이 320,000원에서 70,000원으로 바뀌고 집행액은 0원으로 유지됐다. 화면 시험은 브라우저에서 빌드한 Wasm을 로컬 서버와 PostgreSQL에 연결해 진행했다. 네이티브 요청 검사는 별도로 실행했다.

3-4에서 [예산 편성·공동 결재·변경](budgets.md)을 구현했다. 기획부장이 두 부서의 1학기 예산 559,000원을 제출하고 학회장과 부학회장이 승인한 뒤 [전체 금액](screenshots/budget-overview.png)을 확인했다. [홍보부장 화면](screenshots/budget-small.png)에는 소속 부서의 154,000원만 표시됐다. 결재에 제출한 예산안은 모든 부장이 공식 기록에서 읽을 수 있다.

3-3에서 [PostgreSQL 장부](journal-db.md)와 [전표 저장·조회 코드](../crates/db/src/journal.rs)를 추가했다. 두 연결에서 전표 등록과 월 마감이 같은 조직 안에서 순차 처리되는지 확인했다. 120건을 DB에 저장하고 다시 읽어 금액과 해시를 대조했다. 시험용 스키마의 75번 적요 변경을 검출했다. 운영 모드의 `check-db`에서 소유자 계정은 거절됐고 장부 권한을 제한한 시험 계정은 통과했다.

3-2에서 [장부 기장과 정정](ledger.md)을 구현했다. [장부](../crates/core-accounting/src/ledger.rs)는 결의가 승인되면 예약하고 지출 확정 시 실제 집행액을 반영한다. 정정 시 원전표에 연결된 역분개를 새로 추가한다. [해시 사슬 검사](../crates/core-accounting/src/chain.rs)는 첫 불일치 번호를 반환하고 이전 마감 봉인본과 대조한다.

가상 장부 120건의 수입 581,856원과 지출 240,000원을 대조해 통장 잔액 341,856원을 확인했다. 사본에서 바꾼 전표 75번을 검출했다. [실행 예제](../crates/core-accounting/examples/ledger.rs)에서 12월 지출을 다음 해 1월에 정정하자 12월 말 잔액은 그대로 유지됐다.

3-1에서 [회계 테스트와 실행 방법](accounting-tests.md)을 정리하고 [분개·예산 검사](../crates/core-accounting/src/journal.rs), [증빙 확인](../crates/core-accounting/src/evidence.rs), [정산·마감 조건](../crates/core-accounting/src/settlement.rs), [증빙철과 보존 목록 대조](../crates/core-accounting/src/archive.rs)를 작성했다. 기장 권한은 기존 서류 결재와 대행 기록에서 확인한다. 회계 API와 화면은 후속 단계에서 연결한다.

[무작위 거래 검사](../crates/core-accounting/tests/cases/properties.rs)는 한 번 실행할 때 거래와 예산 변동을 각각 최소 6,144건 만든다. 3-3에서는 [직접 SQL 검사](../crates/db/tests/cases/journal.rs)의 시험용 테이블을 실제 전표와 분개 줄로 교체했다.

## 2단계 구현

| 단계 | 결과 |
|---|---|
| 2-1 결재 테스트 | [동작 테스트 15개](../crates/core-approval/tests/review.rs)와 제출본을 수정할 수 없는지 확인하는 컴파일 검사 1개 통과 |
| 2-2 결재 규칙 | [문서 상태와 버전](../crates/core-approval/src/lib.rs), [결재 자격과 결정](../crates/core-approval/src/review.rs) 구현. 네이티브와 Wasm 빌드 통과 |
| 2-3 대행 | [대행 규칙](../crates/core-approval/src/delegation.rs)과 [대행 테스트 15개](../crates/core-approval/tests/delegation.rs) 통과. 사전 지정과 무응답 동의, 권한 제한, 복귀 시 종료 검증 |
| 2-4 서류·대행 저장과 API | [PostgreSQL 저장 구조](../crates/db/migrations/0004_approval.sql)와 [서류·대행 API](approval-api.md) 구현. 공식 기록 공개, 결재 동시 요청, 대행 동의, 2단계 인증 후 복귀를 검증했다. |
| 2-5 작성 화면과 결재함 | [일반 서류 작성과 결재함](desktop-reviews.md), [검토·제출 동작](../ui-app/src/events/reviews.rs), [화면 테스트](../ui-app/src/reviews/tests.rs) 구현. 자동 저장, 승인·반려와 수정본 통과, 부서 교정을 확인했다. |
| 2-6 결재 알림 | [결재 요청·결과와 3일 재알림](notifications.md), [WebSocket](../crates/server/src/auth/workspace/approval/socket.rs), [오른쪽 알림 목록](screenshots/notifications.png)을 구현했다. |
| 2-7 설정 변경 | [운영 설정 공동 결재](settings.md)와 [적용 이력](../crates/db/migrations/0006_settings.sql)을 구현했다. 관리자가 제안하고 학회장·부학회장이 직접 승인하면 로그인 실패 한도, 잠금 시간과 세션 만료가 변경된다. |

[체육대회 예제](approval.md)를 실행해 학회장 승인 후 부학회장이 반려한 v1과, 두 사람이 다시 승인해 통과한 v2를 확인했다. 다른 부서의 공식 기록은 읽을 수 있어도 결재 자격을 얻지 않는다. 학회장단 제출 건의 담당 부서를 바로잡으면 같은 버전에서 새 검토 회차가 시작되며 이전 회차의 승인 요청은 거절된다.

[대행 예제](delegation.md)에서는 7일이 지난 후에도 부학회장과 부장 4명의 동의만으로는 대행이 시작되지 않았다. 부장 5명이 동의한 시점부터 지정된 총무부장이 학회장 자리를 맡았고 부학회장이 별도로 승인한 뒤 통과했다. 학회장 로그인 완료를 입력하자 대행이 즉시 종료됐다. 대행자가 승인한 지출은 종료 후에도 본인이 기장할 수 없었다.

서버는 초안과 제출본을 분리해 저장한다. 제출본은 모든 부서의 공식 기록 검색 결과에 나타나며, 초안과 검토 의견은 별도 권한으로 보호한다. 같은 부서의 부장 두 명이 동시에 승인했을 때 한 명의 결정만 남았다. 대행 중에는 초대 승인과 가입을 통한 역할 부여를 막는다. 부재자의 비밀번호 확인만으로는 대행이 끝나지 않고 2단계 인증까지 마쳐야 종료된다. 대행 예약과 만료는 분 단위 예약 작업과 관련 요청에서 판정한다. 광장 공지, 첨부 파일과 지출 금액 예약은 아직 처리하지 않는다.

## 1단계 구현

| 단계 | 결과 |
|---|---|
| 1-1 공용 타입 | [금액·식별자·직책·상태·오류](../crates/core-types/src/lib.rs) 구현. 일반 테스트 7개, 컴파일 오류 검증 2개, Wasm 빌드 통과 |
| 1-2 DB | [SQLx 마이그레이션](../crates/db/migrations/0001_foundation.sql)과 [DB 테스트](../crates/db/tests/foundation.rs) 작성. PostgreSQL 18.7에서 7개 테이블 생성·재실행, 통합 테스트 6개, 동시 기록 200건 검증. Compose 실행 확인이 남아 체크박스는 보류 |
| 1-3 서버 | [Axum 서버](../crates/server/src/main.rs), [상태 확인 API](../crates/server/src/lib.rs), 환경 설정·공용 오류 응답·요청 기록 구현. 실제 HTTP 요청 확인 |
| 1-4 인증 | [인증 API](../crates/server/src/auth/mod.rs)와 [DB 변경](../crates/db/migrations/0002_auth.sql) 구현. 초대·공동 승인·가입·로그인·TOTP·세션 폐기·잠금 통합 테스트 5개 통과 |
| 1-5 권한 | [권한 규칙](../crates/core-types/src/access.rs)·[DB 변경](../crates/db/migrations/0003_access.sql)·[업무 API](../crates/server/src/auth/workspace/mod.rs) 구현. 역할별 테스트 3개와 PostgreSQL 통합 테스트 5개 통과 |
| 1-6 앱 기본 화면 | [Tauri 2 창](../apps/desktop/src-tauri/src/main.rs), [Rust/Wasm 화면](../ui-app/src), [빌드 명령](../xtask/src/ui.rs) 구현. Windows 실행과 시험 계정 로그인 확인 |
| 1-7 방 목록 연결 | [공용 타입](../crates/core-types/src/workspace.rs), [서버 조회](../apps/desktop/src-tauri/src/session/mod.rs), [방·공식 기록 화면](../ui-app/src/live.rs), [요소 ID 중복 검사](../ui-app/src/tests.rs) 구현. Windows에서 역할별 표시를 확인 |
| 1-8 시험 자료 생성 | [생성 명령](seed.md)과 [Windows 실행 스크립트](../scripts/try-seed.ps1) 구현. 10명 로그인, 부서 4개, 방 7개와 예시 자료 확인 |

### 시험 자료 검증

PostgreSQL 18.7의 빈 시험 DB에 `cargo run --locked -p server -- seed`를 실행했다. 가상 구성원 10명, 부서 4개, 방 7개가 생성됐다. 방마다 대화와 일반 파일 이름을 한 건씩 넣고 공식 서류·장부·회의록·보고를 한 건씩 공개했다. 실제 회계 거래는 생성하지 않았다.

10명 모두 인증 API로 로그인해 직책별 메뉴와 방을 확인했다. 학회장과 부학회장, 총무부장 두 명은 각각 다른 인증 앱 키로 2단계 인증을 거쳤다. 같은 DB에서 명령 두 건을 동시에 실행하자 한 건만 성공했다. 파일 등록을 실패시킨 경우 조직·계정·방·감사 기록이 함께 취소됐다. 운영 환경, 설정 누락, 추가 인수, 기존 조직이 있는 DB에서 생성을 거절했다.

Windows에서 기획부장·총무부장·학회장으로 각각 [임시 실행](seed.md)을 검증했다. 세 계정 모두 홍보부 공식 서류를 열람했으며 세 계정 중 학회장만 홍보부 방으로 이동할 수 있었다. 앱을 닫은 뒤 시험용 프로세스와 임시 폴더가 정리되고 기존 DB 환경 변수가 복원됐다.

### 데스크톱 앱 검증

2-7에서는 [설정 변경 요청](screenshots/setting-confirm.png)을 관리자가 제출했고, [학회장 결재함](screenshots/setting-review.png)에서 승인한 뒤에도 현재 값은 30일이었다. 부학회장이 승인한 뒤 [운영 설정 이력](screenshots/setting-small.png)과 현재 값이 7일로 바뀌었다. 학회장단에게 변경 요청 단추가 노출되지 않았고, 1320×850과 1100×700에서 중복 ID와 대화상자 가로 넘침이 없었다. 실제 Axum과 임시 PostgreSQL에 시험용 연결로 접속한 독립 브라우저에서 확인했다. 네이티브 명령 경로 검사와 Windows 빌드는 별도 실행했다.

2-6에서는 Rust/Wasm 화면을 독립 브라우저에서 열고 시험용 통신 코드로 Axum 서버와 임시 PostgreSQL에 연결했다. 작성 중 다른 계정이 제출했을 때 알림이 도착하고, 이동 취소 후 본문이 유지됐다. 알림으로 서류를 열고 읽음 처리, 승인과 요청 종료, WebSocket 단절 중 제출한 서류의 재연결 후 수신, 로그아웃 시 목록 초기화를 확인했다. 1320×850과 1100×700에서 패널을 확인했다. Windows 앱을 빌드하고 [네이티브 연결](../apps/desktop/src-tauri/src/session/notifications.rs)의 인증 헤더, 소켓 재사용과 연결 유지 응답을 별도 검사했다. WebView2 창에서 전체 과정을 직접 확인하는 검증은 남아 있다.

2-5에서는 Windows 실행 파일을 다시 빌드했다. 빌드한 Rust/Wasm 화면을 독립 브라우저에서 열고 시험용 통신 코드로 실제 Axum 서버와 임시 PostgreSQL에 연결했다. 1320×850에서 기획부장 작성·자동 저장 → 학회장 의견과 승인 → 부학회장 반려 → 수정본 제출 → 두 사람 승인과 통과를 확인했다. 홍보부장은 공식 기록에서 새 본문을 읽었고 기획부 방 이동 단추는 보이지 않았다. 1100×700에서는 미저장 이동 경고와 초안 재개, 학회장 제출 후 부학회장의 부서 교정, 새 담당 부장의 승인을 확인했다.

두 시나리오에서 브라우저와 서버 사이의 시험용 연결은 네이티브 명령을 대신했다. [네이티브 코드](../apps/desktop/src-tauri/src/session/mod.rs)의 11개 서류 작업은 별도로 요청 경로와 메서드, 임기와 인증 헤더, 저장 요청의 중복 방지 키를 검사했다. 이번 결재 흐름을 Windows WebView2 창에서 처음부터 끝까지 실행하는 검증은 남아 있다.

1-7에서는 PostgreSQL과 Axum 서버에 연결한 Windows 앱으로 가상 계정 12개를 확인했다. 부서 4개와 공통 방 3개가 있는 시험 임기에서 일반 부장에게 2개, 총무부장에게 4개, 학회장·부학회장·감사에게 7개, 관리자에게 0개의 방이 보였다. 기획부장이 기획부의 대화와 파일 이름을 읽고 홍보부의 공개 서류를 종류와 제목으로 검색해 본문을 열었다. 이때 홍보부는 방 목록에 없었고 서류에 ‘방 열기’도 표시되지 않았다.

같은 계정으로 지난 임기를 선택하자 감사 직책과 읽기 전용 방 3개가 표시됐다. 현 임기의 대화는 남아 있지 않았다. 다시 현 임기로 전환해 기획부장 소속을 회수한 뒤 방을 열었다. 앱이 이전 메뉴·방 목록·본문·상세 패널을 모두 비우고 재로그인을 안내했다. 최종 시험에서 발급한 세션 15개가 모두 폐기됐고 감사 기록 검증 오류는 0건이었다. 검증에 사용한 임시 DB와 앱 프로필은 삭제했다.

방에서 [대화](chat.md)를 주고받고 50건씩 조회하며 [일반 파일](files.md)을 관리할 수 있다.

Windows의 WebView2에서 1440×900 창을 열고 7개 메뉴, 부서와 탭 전환, 검색, 공식 기록 상세, 규율 초안, 계정과 체험 종료를 확인했다. 창 너비를 1280px 아래로 줄였을 때 오른쪽 패널이 접혔고 패널 단추와 Esc로 열고 닫을 수 있었다. 최소화는 Windows 창 상태로, 최대화·복원은 실제 크기 변화로, 종료는 프로세스의 정상 종료로 확인했다.

임시 PostgreSQL과 실제 Axum 서버에서 가상 학회장 계정을 만들고 데스크톱 앱의 이메일·비밀번호와 6자리 인증번호 입력을 거쳤다. 임기와 직책에 맞는 메뉴가 표시됐고 체험용 서류와 금액은 노출되지 않았다. 앱에서 로그아웃한 뒤 DB에 세션 폐기가 기록됐고 감사 기록 검증 오류는 0건이었다. 검증 후 두 시험 DB를 포함한 임시 클러스터를 정리했다.

최적화한 Wasm을 Edge에서 1440×900, 1280×760, 1100×700 크기로 검사했다. 각 크기에서 7개 메뉴와 방 탭, 공식 기록 종류 전환과 상세 열기를 확인했다. 검사 중 알림 닫기 단추에 접근성 이름을 보완했다. 재검사한 메뉴에서 이름 없는 단추, ID 중복, 가로 넘침은 없었다. 1-7부터는 `cargo test --locked -p ui-app`이 고정 화면과 동시에 표시되는 메뉴, 목록, 패널, 대화상자를 HTML로 파싱해 ID 중복과 단추·입력란의 ID 누락을 검사한다.

참고한 사이 커밋의 라이선스 표기는 `UNLICENSED`다. 기획서의 사양으로 UI와 빌드 코드를 별도 작성하고 기존 학생회 표지와 산수화를 활용했다. macOS 빌드와 창 효과, 실제 마우스로 창 이동·모서리 크기 조절은 검증 전이다. Windows 시험판은 GitHub Releases에서 제공한다.

### 권한 검증

기획서의 구성원 10명과 감사·관리자까지 가상 계정 12개로 각각 로그인했다. 부서가 4개이고 프로젝트가 없는 임기에서 일반 부장은 방 2개, 총무부장은 4개, 학회장·부학회장·감사는 7개, 관리자는 0개를 받았다. 감사만 해당 임기의 감사 로그를 읽을 수 있었고 전후 값은 응답에서 제외했다.

기획부장은 홍보부의 공식 서류·장부·회의록·보고를 목록, 제목 검색, 직접 링크로 읽었다. 홍보부의 대화·일반 파일 정보 조회와 글 작성·수정은 403이었다. 다른 조직·미배정 임기의 직접 링크와 초안은 404였다. 공개 시각이 같은 기록 53건을 50건과 3건으로 나누어 중복 없이 조회했다.

지난 임기 감사와 현 임기 부장 직책을 가진 한 계정에서 두 임기의 권한을 따로 확인했다. 임기를 닫은 뒤에는 다시 로그인해 이전 방을 읽을 수 있었고 글쓰기는 차단됐다. 프로젝트에서 나간 뒤에는 과거 요청 키를 다시 보내도 거절됐다. 동일 요청 두 건을 동시에 보내면 메시지 한 건만 저장됐다. 한글 4,000자는 저장됐고 4,001자는 400이었다.

별도로 로컬 HTTP 서버에서 학회장 가입·재시작·2단계 인증 후 임기 선택, 광장 글 작성·재전송·수정·검색, 회계실 작성 거절, 로그아웃 뒤 조회 차단을 확인했다. 요청 기록에 세션 토큰, 시험 본문, 검색어, 방·메시지 식별자가 남지 않았다.

1단계에서는 가상 본문으로 공개 범위를 검증했다. 2-4부터 일반 서류의 실제 제출본도 같은 공식 기록 경로로 읽는다. 장부 기록과 파일 버전 저장은 이후 단계에서 연결한다. 현재 파일은 이름·식별자 등 정보만 제공한다.

### 인증 검증

일반 초대는 학회장과 부학회장이 모두 승인해야 쓸 수 있다. 승인 후 부학회장의 권한이 회수되거나 임기가 닫히면 가입을 거절했다. 동일 초대와 로그인 인증 요청을 두 번씩 동시에 전송했을 때 각각 한 번만 성공했다. 계정별 5회 실패 후 15분 잠금, 잠금 해제, 30일 미사용 만료와 기기별 접근 제한도 검증했다.

실제 로컬 HTTP 서버에서 학회장 시험 계정을 등록하고 서버를 재시작했다. 별도로 계산한 6자리 인증번호로 로그인하고, 로그아웃한 세션 요청이 401을 반환하는 것을 확인했다. 가입 때 쓴 인증번호의 재사용은 거부됐다. 별도 시험 DB에서는 PowerShell 예제로 관리자 가입부터 로그아웃까지 확인했다.

### 서버 실행 검증

임시 DB에 마이그레이션을 적용하기 전 `/api/v1/ready`가 503을 반환했다. 마이그레이션을 실행하자 같은 서버에서 200으로 바뀌었다. DB가 응답하지 않는 조건에서도 `/api/v1/health`는 200을 반환했고 준비 상태 검사는 약 2초 후 503으로 끝났다. Windows 종료 신호를 보낸 뒤 서버가 정상 종료됐다.

실제 HTTP 요청 6건의 응답과 로그에서 요청 ID가 일치했다. 원본 주소·쿼리·헤더·본문에 넣은 시험용 값은 로그에 없었다. 서버 종료 후 임시 PostgreSQL도 중지했다. 구성원 정보와 운영 DB는 사용하지 않았다.

## 첫 설계안

[화면 시안](design/index.html)에서 다섯 역할을 비교할 수 있다. [화면 설계](design/README.md)에는 공식 기록의 공개 시점과 별도 제한 자료, [서버 설계](design/server.md)에는 데이터 관계·조회 계약·동시 결재 처리·검증 사례를 정리했다. 시안은 개발 준비 중에도 검토할 수 있는 독립 자료다. 운영 앱과 DB에는 연결되지 않는다.

Node에서 가상의 화면 요소로 시안의 출력과 상태 전환을 점검했다. 5개 예시 계정, 규율 55개 조항, 다른 부서의 공식 기록과 방 접근 구분, 자기 결재 제외, 공동 승인 후 예산 예약, 반려 사유 길이, 감사 읽기 전용을 확인했다. 브라우저 창을 활성화할 수 없어 실제 화면 배치는 확인하지 못했다.

## 준비 작업

| 단계 | 상태 | 결과 / 남은 일 |
|---|---|---|
| 0-1 자료 수집 | 진행 중 | `규율.md` v0.1 초안 수령·원본 보존·기획서 대조 완료. 구성원 명단과 학교 공식 규정 등은 미수령 |
| 0-2 개발 도구 | 부분 완료 | Rust·Node·C++ Build Tools·Wasm·Tauri 2와 WebView2 빌드 및 실행 확인. PostgreSQL 18.7 임시 실행 완료. Docker 실행 확인 보류 |
| 0-3 공용 계정 | 대기 | 학생회 소유 계정과 관리자 2명 지정 필요 |
| 0-4 저장소·구조 | 부분 완료 | [프로젝트 전용 공개 저장소](https://github.com/kimyubin33/council-hub)를 연결했다. 학생회 공용 계정으로의 이전과 분기 보호는 남아 있다. |
| 0-5 자동 검사 | 구성 | 3개 OS의 코드 검사와 Wasm 빌드, Linux의 Compose DB 검증, 태그별 Windows 설치 파일과 ZIP 생성을 구성했다. |

체크박스는 모든 하위 조건을 충족한 뒤에만 변경합니다. 지금은 PLAN의 0단계 항목을 완료로 표시하지 않습니다.

## 규율 수령과 설계 확인

`규율.md`는 헌장 18조·세칙 33조·부칙 4조와 부록 3개로 구성된 v0.1 초안이다. 파일 수령은 시행 의결이나 앱의 규율 제정 표결 통과를 뜻하지 않는다. [기획서 대조 기록](decisions/0002-rules-review.md)에 차이와 후속 반영 항목을 기록했다. 공식 기록의 전체 열람 정책은 사용자 확인을 받아 PLAN 3장과 1단계 권한 통과 조건을 수정하고 서버에 적용했다.

## 검증 기록

5-3 구현 후 자동 테스트 342개가 통과했다. 일반 검사 192개, [자체 AI 연결 검사](../crates/ai/src/ollama/tests.rs) 9개, [평가 자료 검사](../crates/ai/examples/local_eval.rs) 2개, PostgreSQL 18 통합 검사 104개, Windows 데스크톱 35개다. 데스크톱 검사에는 실제 모델 응답과 모델 받기 검사가 포함된다. 일반 검사와 중복되는 AI 공통 검사 9개, 브라우저 시나리오와 모델별 평가 43건은 추가로 세지 않았다.

5-2 구현 후 자동 테스트 326개가 통과했다. 일반 검사 191개, PostgreSQL 18 통합 검사 104개, Windows 데스크톱 검사 31개다. [클라우드 요청과 스트리밍](../crates/server/src/cloud/tests.rs), [한글 바이트 경계](../crates/server/src/cloud/sse.rs), [공동 결재와 한도·알림](../crates/server/tests/cases/ai.rs), [운영 설정 표시](../ui-app/src/settings.rs)를 추가 검사했다. 재실행은 합계에서 제외했다.

5-1 구현 후 자동 테스트 313개가 통과했다. 일반 검사 181개, PostgreSQL 18 통합 검사 101개, Windows 데스크톱 검사 31개다. [모의 제공자 검사 9개](../crates/ai/tests/streaming.rs)와 [사용량 DB 검사 4개](../crates/db/tests/cases/ai_usage.rs)를 추가했다. 예제 실행과 중복 실행은 합계에서 제외했다.

4-7 구현 후 자동 테스트 300개가 통과했다. 일반 검사 172개, PostgreSQL 18 통합 검사 97개, Windows 데스크톱 검사 31개다. 브라우저·WebView2 실행 검사와 중복 실행은 합계에서 제외했다.

Windows에서 전체 화면이 활성화되면 미리보기가 보류되는 것을 확인했다. 별도 테스트 데스크톱에서는 1920 × 1080 화면의 (0, 556)에 464 × 184 창이 표시됐다. 포커스를 가져가지 않는 창 속성, 카드 밖 클릭 통과 속성, 체험 알림 닫기·열기, 방해 금지 후 묶음 표시, 자동 퇴장, 본 창과 함께 종료되는 동작을 확인했다. 마우스 위치별 판정과 시간 정지는 단위 테스트로 검사했다. 두 PC 간 전달 시간, 실제 포인터 조작과 macOS 실기 동작은 추가 확인이 필요하다.

4-8d까지 자동 테스트 292개가 통과했다. 일반 검사 171개, PostgreSQL 18 통합 검사 97개, Windows 데스크톱 검사 24개다. [규율 통합 검사](../crates/server/tests/cases/rules.rs)에서 서명, 공고, 제정과 부결, 시행 시각, 설정 변경과 이력 보존을 확인했다. 브라우저 검사와 중복 실행은 합계에 포함하지 않았다.

4-8c까지 자동 테스트 285개가 통과했다. 일반 검사 167개, PostgreSQL 18 통합 검사 95개, Windows 데스크톱 검사 23개다. [학생회 활동 통합 검사](../crates/server/tests/cases/council.rs)에서 방 권한, 독립적인 공동 동의, 기한과 회의 안건, 보고자 교대와 공식 기록 반영을 확인했다. 재실행과 브라우저 화면 검사는 합계에 포함하지 않았다.

4-8b까지 자동 테스트 279개가 통과했다. 일반 검사 166개, PostgreSQL 18 통합 검사 91개, Windows 데스크톱 검사 22개다. [정기 회의 통합 검사](../crates/server/tests/cases/regular.rs)에서 일정 변경과 중복 제출, 의견 순서, 진행자 교대, 헌장 개정과 직무 조정 표결, 확정 기록을 확인했다. 브라우저 화면 검사와 재실행은 합계에 넣지 않았다.

4-8a까지 자동 테스트 274개가 통과했다. 일반 검사 164개, PostgreSQL 18 통합 검사 88개, 데스크톱 검사 22개다. 규율 메뉴를 반영해 권한 검사와 [분담 검사](../crates/server/tests/cases/work.rs)를 다시 실행했다. 평균의 절반과 1.5배에 해당하면 경고하지 않고, 넘김 요청만으로 담당자가 바뀌지 않으며, 기한 초과가 누적돼도 권한이 바뀌지 않는지 확인했다. 재실행과 화면 시험은 합계에서 제외했다.

4-6까지 자동 테스트 268개가 통과했다. 일반 검사 162개, 임시 PostgreSQL 18 통합 검사 84개, 네이티브 데스크톱 검사 22개를 합했다. [SQLite 검사](../crates/client-core/src/lib.rs)에서 저장본 분리와 변조 검출, 용량 제한을 확인했다. [연결 검사](../apps/desktop/src-tauri/src/session/offline/tests.rs)에서 동일 조건의 조회만 복원하고 권한 변경 시 캐시를 폐기하는지 검증했다. 화면 시험과 재실행은 합계에서 제외했다.

4-5까지 자동 테스트 260개가 통과했다. 일반 검사 158개, 임시 PostgreSQL 18 통합 검사 84개, 네이티브 데스크톱 검사 18개를 합했다. [현황판과 계정 검사](../crates/server/tests/cases/hub.rs)에서 배정 범위, 완료와 재개, 24시간 경과, 다른 방의 공식 기록 검색, 비공개 일정 보호, 알림 읽음, 비밀번호 변경과 인증 앱 등록을 확인했다. 브라우저 검사와 같은 검사의 재실행은 제외했다.

4-4까지 자동 테스트 253개가 통과했다. 일반 검사 155개, 임시 PostgreSQL 18 통합 검사 81개, 네이티브 데스크톱 검사 17개를 합했다. [일정 통합 검사](../crates/server/tests/cases/calendar.rs)에서 공개 범위, 동시 변경 감지, 반복 회차 알림과 구독 주소 교체·해지를 검증했다. [정산](../crates/server/tests/cases/receipts.rs)과 [회의](../crates/server/tests/cases/meetings.rs)에서는 원본에 따른 자동 마감 갱신과 담당자별 노출을 확인했다. 브라우저 검사와 재실행은 합산하지 않았다.

4-3까지 자동 테스트 243개가 통과했다. 일반 검사 149개, 임시 PostgreSQL 18 통합 검사 78개, 네이티브 데스크톱 검사 16개를 합했다. [회의 통합 검사](../crates/server/tests/cases/meetings.rs)에서 정족수와 상정 동의, 접속 만료, 발언 정정, 동시 투표와 무기명 집계, 찬반 동수, 수정본 확인 초기화, 기한 경과 처리와 다른 방의 확정본 열람을 확인했다. 브라우저 검사와 재실행은 합산하지 않았다.

4-2까지 자동 테스트 233개가 통과했다. 일반 검사 143개, 임시 PostgreSQL 18 통합 검사 75개, 네이티브 데스크톱 검사 15개를 합했다. [대화 화면](../ui-app/src/chat.rs) 2개, [대화 API와 실시간 전달](../crates/server/tests/cases/chat.rs) 4개, [데스크톱 요청](../apps/desktop/src-tauri/src/session/chat.rs) 1개가 추가됐다. 재실행과 별도의 브라우저 검사는 포함하지 않았다.

4-1까지 자동 테스트 226개가 통과했다. 일반 검사 141개, 임시 PostgreSQL 18 통합 검사 71개, 네이티브 데스크톱 검사 14개를 합했다. [파일 화면](../ui-app/src/files.rs) 2개, [저장소](../crates/server/tests/storage.rs) 2개, [파일 API](../crates/server/tests/cases/files.rs) 4개, [데스크톱 요청](../apps/desktop/src-tauri/src/session/files.rs) 1개가 추가됐다. 재실행과 별도의 브라우저 검사는 포함하지 않았다.

3-11까지 자동 테스트 217개가 통과했다. 일반 검사 137개, 임시 PostgreSQL 18 통합 검사 67개, 네이티브 데스크톱 검사 13개를 합했다. 동일한 검사의 재실행과 브라우저 검증은 제외했다. [회계 통과 조건](accounting-tests.md)에서 가상 거래 120건을 3~6월 통장 내역과 모두 연결했다. 결산에서 계산한 잔액, 장부와 통장 잔액이 880,000원으로 일치했다. [격리된 장부 사본](../crates/db/tests/cases/journal.rs)에서 75번 전표를 변경한 뒤 최초 오류로 75번을 검출했다.

3-10까지 자동 테스트 211개가 통과했다. 일반 검사 135개, 임시 PostgreSQL 18 통합 검사 64개, 네이티브 데스크톱 검사 12개를 합했다. [개시 검사](../crates/server/tests/cases/opening.rs)에서 공동 승인 전 기장 금지, 반려 후 재요청, 중복 방지와 잔액을 확인했다. 이전 거래 120건 중 3월 31건은 통장 대조 차이 0원이며 미연결 전표가 없었다. 브라우저 검증과 재실행은 합산하지 않았다.

3-9까지 자동 테스트 204개가 통과했다. 일반 검사 131개, 임시 PostgreSQL 18 통합 검사 62개, 네이티브 데스크톱 검사 11개를 합했다. [월 마감 통합 검사](../crates/server/tests/cases/closing.rs)에서 원본 확인과 선지급 사유 누락, 결재 도중 통장 대조 버전 변경, 재요청, 마감 이후 변경과 내려받기 권한을 확인했다. [화면 검사](../ui-app/src/closing.rs)와 [출력 검사](../crates/server/src/auth/workspace/approval/closing/output.rs)에서는 기간 경계, 분실 표시와 긴 한글 항목 120개의 페이지 나눔을 확인했다. 브라우저 검증과 재실행은 합산하지 않았다.

3-8까지 자동 테스트 197개가 통과했다. 일반 검사 128개, 임시 PostgreSQL 18 통합 검사 59개, 네이티브 데스크톱 검사 10개를 합했다. [대조 규칙](../crates/core-accounting/src/bank.rs), [파일·화면 검사](../ui-app/src/bank/tests.rs), [서버 통합 검사](../crates/server/tests/cases/bank.rs)로 입출금 방향, 월 경계, 전표 중복 사용, 동시 재전송, 담당자 순환, 사유 비공개, 마감 후 변경 차단을 확인했다. 새 DB에서 스키마 적용을 두 번 확인한 뒤 제한된 앱 계정으로 조회와 변경 차단을 확인했다. 브라우저 시나리오와 재실행은 합산하지 않았다.

3-7까지 자동 테스트 186개가 통과했다. 일반 검사 121개, 임시 PostgreSQL 18 통합 검사 56개, 네이티브 데스크톱 검사 9개를 합했다. [장부 화면 검사](../ui-app/src/ledger/tests.rs)와 [통합 검사](../crates/server/tests/cases/ledger.rs)로 공식 기록 열람, 대행 종료 후 승인자의 정정 금지, 재전송과 중복 정정 차단, 마감 경계와 해시 불일치를 확인했다. 새 DB에 마이그레이션을 두 번 적용하고 별도 앱 계정으로 권한 검사와 조회를 실행했다. 화면 시나리오와 재실행은 합산하지 않았다.

3-6까지 자동 테스트 178개가 통과했다. 일반 검사 117개, 임시 PostgreSQL 18 통합 검사 53개, 네이티브 데스크톱 검사 8개를 합했다. [증빙 화면 검사](../ui-app/src/receipts/tests.rs)와 [정산 통합 검사](../crates/server/tests/cases/receipts.rs)에서 중복·지연 등록, 자기 확인 금지, 연속 대조 제한, 불일치·분실, 초과분 공동 결재와 동시 확정을 검증했다. 기존 예산 변경 검사도 영수증 등록과 실물 대조를 거쳐 기장하도록 변경했다. 별도 화면 시나리오와 OCR 시험, 재실행은 합산하지 않았다.

3-4까지 자동 테스트 160개가 통과했다. 일반 검사 111개, 임시 PostgreSQL 18 통합 검사 43개, 네이티브 데스크톱 검사 6개를 합했다. [예산 화면 검사](../ui-app/src/budgets/tests.rs)에서 집행률 경계와 큰 정수 전달을 확인했다. [예산 통합 검사](../crates/server/tests/cases/budgets.rs)에서 중복 요청, 대행과 자기 결재, 부서별 조회 범위, 결재 중 권한·예약액 변동, 취소 전표와 임기 종료를 검증했다. 별도로 브라우저에서 데스크톱 호출을 시험용 연결로 대체해 빌드한 Wasm과 로컬 서버 및 DB를 함께 확인했다.

3-3까지 자동 테스트 151개가 통과했다. 일반 검사 108개, 임시 PostgreSQL 18 통합 검사 38개, 네이티브 데스크톱 검사 5개를 합했다. 기존 시험용 장부 검사 1개를 실제 장부 검사 6개로 교체했다. 새 DB에 마이그레이션을 두 번 실행해 이력이 일치하는지 확인했고, 별도로 제한된 DB 계정의 추가 허용과 수정 차단을 확인했다.

3-2까지 자동 테스트 146개가 통과했다. 일반 검사 108개, 임시 PostgreSQL 18 통합 검사 33개, 네이티브 데스크톱 검사 5개를 합했다. 3-1의 134개에 [장부 동작 검사](../crates/core-accounting/tests/cases/ledger.rs) 6개, [해시 사슬과 가상 장부 검사](../crates/core-accounting/tests/cases/chain.rs) 5개, 기존 전표를 변경할 수 없는지 확인하는 컴파일 검사 1개를 추가했다. 무작위 검사의 개별 거래와 재실행은 횟수에 더하지 않았다.

2-7까지 자동 테스트 107개가 통과했다. 일반 검사 70개, 임시 PostgreSQL 통합 검사 32개, 네이티브 데스크톱 검사 5개를 합한 수치다. 첫 서명자가 뒤늦게 이해관계자로 지정되거나 직책이 회수되면 최종 서명과 설정 적용이 함께 취소됐다. 로그인 잠금 변경과 세션 만료 단축·연장도 검증했다. 별도의 `seed-settings` 실행으로 임시 계정 11명과 안내용 세 계정을 확인했다. 브라우저를 이용한 화면 확인은 이 수치에서 제외했다.

| 검사 | 결과 |
|---|---|
| `cargo fmt --all -- --check` | 통과 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 통과 |
| `cargo build --workspace --locked` | Build Tools 설치 후 통과 |
| `cargo test --workspace --locked` | 공용 타입 14개, 결재 32개, 회계 45개, 서버 32개, 파일 저장소 2개, 화면 53개, AI 9개, 클라이언트 캐시 3개, 비밀값 탐지 2개. DB가 필요한 104개는 별도 실행 |
| `cargo test --locked -p server --test auth -- --ignored --test-threads=2` | 인증 5개, [업무 권한](../crates/server/tests/cases/access.rs) 5개, [시험 자료 생성](../crates/server/tests/cases/seed.rs) 2개, [서류·대행](../crates/server/tests/cases/approval.rs) 6개, [알림](../crates/server/tests/cases/notifications.rs) 3개, [설정](../crates/server/tests/cases/settings.rs) 4개, [클라우드 AI](../crates/server/tests/cases/ai.rs) 3개, [예산](../crates/server/tests/cases/budgets.rs) 5개, [지출 결의](../crates/server/tests/cases/expenses.rs) 6개, [정산과 증빙](../crates/server/tests/cases/receipts.rs) 5개, [장부](../crates/server/tests/cases/ledger.rs) 3개, [통장 대조](../crates/server/tests/cases/bank.rs) 3개, [월 마감](../crates/server/tests/cases/closing.rs) 3개, [장부 개시](../crates/server/tests/cases/opening.rs) 2개, [동시 요청](../crates/server/tests/cases/idempotency.rs) 3개, [방 파일](../crates/server/tests/cases/files.rs) 4개, [대화](../crates/server/tests/cases/chat.rs) 4개, [회의와 표결](../crates/server/tests/cases/meetings.rs) 3개, [정기 회의](../crates/server/tests/cases/regular.rs) 3개, [학생회 활동](../crates/server/tests/cases/council.rs) 4개, [규율 제정과 개정](../crates/server/tests/cases/rules.rs) 2개, [일정](../crates/server/tests/cases/calendar.rs) 2개, [현황판과 계정](../crates/server/tests/cases/hub.rs) 3개, [분담과 넘김](../crates/server/tests/cases/work.rs) 4개 |
| `cargo test --locked -p db --test foundation -- --ignored` | 16개 통과. 계정·세션, 소속 연결, 직책 교체, 감사 기록 변경 차단, 해시 손상 검출, 마이그레이션 이력 불일치 검출, [장부 검사 6개](../crates/db/tests/cases/journal.rs), [AI 사용량 검사 4개](../crates/db/tests/cases/ai_usage.rs) |
| `cargo test --locked -p server --test http -- --ignored` | 적용 이력이 일치하는 PostgreSQL에서 준비 상태 200 확인 |
| `cargo build -p core-types -p core-approval -p core-accounting --target wasm32-unknown-unknown --locked` | 공용 타입과 결재·회계 규칙 빌드 통과 |
| `compose.yaml` 및 `ci.yml` | YAML 파싱과 기본 설정 확인. Docker 엔진으로 실행하기 전 |
| `cargo xtask secrets` | PowerShell에서 Git 파일 목록을 전달해 통과 |
| `.\scripts\check.ps1` | Git 파일 목록을 전달하고 `cargo xtask check` 전체 검사 통과 |
| `cargo xtask desktop --build-only` | 개발용 Wasm 생성과 Windows 실행 파일 빌드 통과 |
| `cargo xtask ui` | 최적화한 Wasm과 앱 정적 파일 생성 통과 |
| `cargo clippy --locked -p ui-app --target wasm32-unknown-unknown -- -D warnings` | Wasm 전용 화면 코드 검사 통과 |
| 데스크톱 별도 패키지 | 포맷, Clippy, 서버 주소·서류 요청·알림 연결·설정·예산·지출 결의·견적서·증빙·장부·통장 대조·마감·결산·장부 개시 경로와 지출 재전송 키·본문, 방 파일, 대화, 회의, 일정, 현황판·학생회 활동·규율 요청, 알림 캐릭터·오프라인 복구·자체 AI 검사 35개 통과. 이 중 2개는 Ollama를 실행해 별도 검증 |
| GitHub CI | [커밋별 검사 결과](https://github.com/kimyubin33/council-hub/actions/workflows/ci.yml) |

## 0단계 통과 조건

- [ ] 개발 도구 설치 확인과 버전 기록.
- [ ] 구성원 명단 등 수집 진행, 공용 계정 관리 담당 지정.
- [x] 학생회 프로그램 단독 저장소를 kimyubin33 계정에 공개로 개설하고 연결했다.
- [ ] 학생회 공용 계정 소유로 전환하고 분기 보호 설정.
- [x] `cargo build`와 `cargo test` 성공.
- [x] 로컬 비밀값 검사 통과.
- [ ] GitHub push 후 세 OS의 fmt·clippy·test 검사 통과.

Windows 시험판은 [Releases](https://github.com/kimyubin33/council-hub/releases)에서 배포한다. 1단계에는 Docker Compose 재검증과 macOS 앱 실행 확인이 남았다. 다음 작업은 Firebase와 시험 서버를 연결한 실제 Android 기기에서 6단계 통과 조건을 확인하는 것이다. 규율 설정은 여섯 항목을 연동했고 나머지 부록 수치, 한시적 조정과 조항 신설·삭제는 후속 범위다.

이 PC의 PATH에서 Git 경로 앞에 닫히지 않은 따옴표가 있어 Rust 검사 프로세스가 Git을 찾지 못했다. 현재 프로세스에서 Git 경로를 맨 앞에 두면 직접 실행이 가능하다. 시스템 설정은 유지하고 [Windows 검사 스크립트](../scripts/check.ps1)로 프로젝트 파일 목록을 전달해 전체 검사를 실행했다.
