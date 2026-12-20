# 학생회 업무실 화면

구조와 스타일은 이 폴더에서, 화면 동작은 [ui-app](../../ui-app/src)에서 관리합니다. 루트에서 `cargo xtask ui`를 실행하면 [빌드 도구](../../xtask/src/ui.rs)가 Wasm과 필요한 정적 자산을 `dist/`에 넣습니다. 생성된 파일은 직접 고치지 않습니다.

데스크톱 창과 서버 로그인은 [앱 안내](../../apps/desktop/README.md)를 참고하세요.
