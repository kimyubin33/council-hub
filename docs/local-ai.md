# 이 PC에서 자체 AI 준비하기

Windows 앱의 **AI → 이 PC의 모델 설정**을 엽니다. 체험 모드에서도 같은 단추로 설치 상태를 확인할 수 있습니다. 로그인한 구성원은 **내 설정 → 이 PC의 모델 설정**에서도 준비할 수 있습니다.

![Gemma 4 응답 확인 화면](screenshots/local-ai.png)

1. 연결 안내가 나오면 [Ollama 설치 페이지](https://ollama.com/download)에서 운영체제에 맞는 프로그램을 설치해 실행하세요. 이미 설치했다면 실행 상태부터 확인하세요. 앱은 기본 주소 `127.0.0.1:11434`의 API로 확인하므로 프로그램이 꺼져 있어도 같은 안내가 나옵니다.
2. **다시 확인**을 누르고 **E4B** 또는 **E2B**를 선택합니다. 기본은 E4B입니다. 메모리가 8GB 이하인 PC에서는 작은 E2B를 먼저 시도하세요. 실제 실행 가능 여부는 여유 메모리와 그래픽 환경에 따라 달라집니다.
3. 모델이 없으면 **받기**를 누릅니다. 이번 Windows 시험에서 E4B는 약 6.6GB, E2B는 약 4.6GB였습니다. [모델 태그와 용량](https://ollama.com/library/gemma4)은 바뀔 수 있습니다. 설치 파일과 임시 저장 공간은 별도입니다. 자동으로 다운로드하지 않습니다.
4. 진행률은 현재 파일 기준입니다. 다음 파일을 받기 시작하면 수치가 낮아질 수 있습니다. 설정 창을 닫아도 앱이 실행 중이면 계속 받습니다. **받기 중단**으로 요청을 취소할 수 있습니다. 이미 내려받은 파일의 관리는 Ollama가 담당합니다.
5. **예시로 응답 확인**을 누릅니다. 앱은 회의 장소가 학생회관이라는 고정 예시를 보내고 답변에 ‘학생회관’이 들어 있는지와 완료 신호를 확인합니다. 처음 실행할 때는 모델을 메모리에 올리는 시간이 걸립니다. 이 확인은 언어 성능 평가와 별개입니다.

모델 선택은 PC의 앱 설정 폴더에 `local-model.json`으로 저장합니다. 계정의 **자체 AI 사용**은 **내 설정 → 설정 저장**으로 관리합니다. 설치와 고정 예시 확인은 이 스위치를 켜지 않아도 됩니다. [5-4 AI 도우미](ai-panel.md)에서 빠른 답·대화 요약·문장 다듬기를 쓰려면 설정을 켜세요. 예시 확인으로 계정 설정이나 장부가 바뀌지 않습니다.

## 통신과 제한

[데스크톱 명령](../apps/desktop/src-tauri/src/local_ai.rs)은 기본 창에서 상태 조회, 모델 선택, 내려받기, 중단, 예시 확인만 받습니다. 브라우저 코드에서 주소나 명령어, 임의 질문을 넘길 수 없습니다. 모델을 받을 때는 Ollama가 인터넷에 연결됩니다. 앱에서 서버용 API 키나 사용자 로그인 정보를 Ollama에 보내지 않습니다.

[로컬 연결 코드](../crates/ai/src/ollama.rs)는 두 Gemma 4 태그만 허용합니다. [설치 목록](https://docs.ollama.com/api/tags)과 [모델 정보](https://docs.ollama.com/api/show)를 확인하고 원격 모델 표시가 있으면 요청을 중단합니다. HTTP 프록시와 리디렉션은 사용하지 않습니다. 신뢰하는 PC의 Ollama가 해당 포트를 운영해야 합니다. Ollama 자체의 클라우드 기능도 끄려면 [공식 설정 안내](https://docs.ollama.com/faq)를 확인하세요.

[모델 받기](https://docs.ollama.com/api/pull)는 완료 신호와 설치 정보 재확인이 모두 필요합니다. [응답 스트리밍](https://docs.ollama.com/api/chat)은 마지막 사용량을 확인하며, 중단이나 출력 한도 도달을 성공으로 표시하지 않습니다. 자체 AI 비용은 0원입니다. 모델이 없거나 요청이 실패해도 클라우드로 전환하지 않습니다. [규율 찾기](ai-rule-finder.md)에서는 이 PC의 자체 AI로 조항을 고르고 요약합니다. 적용 여부를 묻는 표현을 감지하면 원문과 [클라우드 해석](ai-guidance.md) 단추를 표시합니다.

## 개발과 재검증

프로젝트 루트에서 실행합니다. 앞의 세 검사는 모델 없이 실행할 수 있습니다.

```powershell
cargo test --locked -p ai --features ollama --all-targets
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --no-default-features --features custom-protocol
```

데스크톱 패키지의 기본 기능 `local-ai`가 `ai/ollama`를 켭니다. 기본 기능을 제외한 빌드와 업무 서버에는 어댑터가 포함되지 않습니다. 실제 Android 빌드 검증은 6-1에 진행합니다.

두 모델을 설치한 후 아래 명령으로 [평가 기록](decisions/local-model.md)을 재검증할 수 있습니다. 단일 모델을 시험하려면 첫 명령 끝에 `-- e2b` 또는 `-- e4b`를 붙입니다.

```powershell
cargo run --locked -p ai --features ollama --example local_eval
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml local_ai::tests::real_diagnostics -- --ignored
```

실제 클라우드 키, 학생회 운영 DB나 로그인은 필요 없습니다. 평가 예제는 공개 가능한 시험 입력에 대한 응답만 콘솔에 표시합니다. 실제 대화나 영수증 원본을 저장소에 넣지 마세요.

다운로드까지 시험한 `local_ai::tests::real_model_pull`은 기본 테스트에서 제외됩니다. 이 검사를 별도로 실행하면 Ollama가 인터넷에 연결해 E2B를 받거나 갱신합니다. 이번 검증에서는 프로젝트의 임시 폴더에 받은 모델을 다시 확인했습니다. 검증 후 임시 실행 파일과 모델은 정리했으므로 앱에서 이용하려면 Ollama와 모델을 따로 준비해야 합니다.
