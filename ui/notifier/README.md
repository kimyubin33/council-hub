# 데스크톱 알림 창

[몸통](body.svg)과 [팔](arm.svg)은 이 앱을 위해 따로 그린 SVG입니다. [표정과 카드](notifier.html)는 [스타일 시트](notifier.css)와 [화면 코드](../../ui-app/src/notifier.rs)에서 상태에 맞게 표시합니다.

프로젝트 루트에서 `cargo xtask ui`를 실행하면 앱과 함께 빌드됩니다. 체험 모드에서 [알림 미리보기](../../docs/notifier.md)를 열어 확인할 수 있습니다.

카드의 크기나 위치를 바꾸면 [데스크톱 코드](../../apps/desktop/src-tauri/src/notifier/mod.rs)의 `inside` 판정과 경계 테스트도 함께 수정하세요. 창 너비와 높이는 464 × 184이며, 카드의 왼쪽 위 좌표는 (144, 34), 크기는 300 × 116, 모서리 반지름은 22입니다.
