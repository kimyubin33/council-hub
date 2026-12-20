# 개발 도구 확인

2026-12-19, Windows에서 명령을 실행해 확인했다. 아래 값은 권장 최신 버전 목록이 아니라 이 PC의 관측값이다.

| 도구 | 확인 결과 |
|---|---|
| Cargo | `1.99.1 (5f94df478 2026-08-27)` |
| rustc | `1.99.1 (58cf8f9c3 2026-10-13)` |
| Rust 채널 | `stable-x86_64-pc-windows-msvc` |
| Node | `v24.15.0` |
| Rustfmt·Clippy | 실제 workspace 검사 통과 |
| MSVC C++·Windows SDK | Build Tools 2022 `17.14.38010.16` 설치 완료, 설치 프로그램 종료 코드 0. 네이티브 빌드·테스트 통과 |
| MSVC toolset | `14.44.35207` |
| Wasm target | `wasm32-unknown-unknown` 설치 완료, 빈 UI crate와 공용 타입 빌드 통과 |
| Git | `2.56.0.windows.4` |
| Docker | PATH에서 명령을 찾지 못함 |
| PostgreSQL | Windows x64 18.7, [EDB 배포 압축 파일](https://www.enterprisedb.com/download-postgresql-binaries) 18.7-4의 [체크섬](https://get.enterprisedb.com/postgresql/postgresql-18.7-4-windows-x64-binaries.zip.sha256) 확인. 임시 서버·psql·pgbench 검증 후 종료. 로컬 바이너리는 무시 경로인 `target/pgsql`에 있고 PATH·Windows 서비스 등록은 하지 않음 |
| SQLx | `0.8.6`으로 마이그레이션과 DB 통합 테스트 통과 |
| 서버 | Axum `0.8.9`, Tokio `1.54.2`, tracing-subscriber `0.3.24`. Windows에서 로컬 HTTP 요청·PostgreSQL 연결·정상 종료 확인 |
| 인증 | argon2 `0.5.3`, ring `0.17.14`, totp-rs `5.7.2`. 계정별 암호화와 TOTP 재사용 거부, 서버 재시작 후 로그인 검증 |
| Tauri CLI | 아직 도입하지 않음 |

설치된 Rust target: `x86_64-pc-windows-msvc`, `wasm32-unknown-unknown`, `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`. target 설치만으로 Android SDK·NDK가 준비되었다고 판단하지 않는다.

준비를 마칠 때 Docker·PostgreSQL·Tauri 및 각 플랫폼 도구의 실제 실행 버전을 이 문서에 기록한다. 아직 설치하지 않은 도구를 설치 완료로 표시하지 않는다.
