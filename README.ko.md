<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>실제 아이폰을 USB로 제어하는 로컬 하네스</strong></p>

<p align="center">
  <a href="README.md">English</a> · <b>한국어</b><br />
  <a href="#시작하기">시작하기</a> · <a href="#화면-제어">화면 제어</a> · <a href="#반복-실행">반복 실행</a> · <a href="#구현">구현</a>
</p>

iPhone Harness는 신뢰된 USB 아이폰을 제어하는 Rust CLI와 로컬 MCP 서버입니다. 화면 읽기, 앱 실행, 터치와 키보드 입력을 지원하며 한 연결에서 검증된 여러 동작을 실행합니다.

## 시작하기

Mac에 Rust 1.89 이상과 Xcode Command Line Tools를 설치합니다. 아이폰을 USB로 연결해 컴퓨터 신뢰를 승인하고, CoreDevice 서비스에 필요한 개발자 모드를 켭니다. USB 상태 조회와 화면 캡처는 iOS 27.3.1의 iPhone SE에서 확인했습니다.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
cargo build --release --locked --manifest-path backend/Cargo.toml
export PATH="$PWD/backend/target/release:$PATH"

iphone-harness status --json
iphone-harness tools
iphone-harness observe --limit 20
```

화면을 확인할 때는 잠금을 풀고 디스플레이를 켭니다. 기기가 여러 대라면 `iphone-harness call iphone_list_devices`로 확인한 뒤 원하는 기기의 ID를 `IPHONE_HARNESS_DEVICE`에 지정합니다.

## 화면 제어

```mermaid
flowchart LR
    A[에이전트 또는 스크립트] --> B[CLI / 표준 입출력 MCP]
    B --> C[자체 Rust 백엔드]
    C --> D[USB로 연결된 iPhone]
    D -->|화면 캡처| C
    C -->|글자와 실행 결과| A
```

**화면 읽기.** `observe`는 아이폰 화면을 캡처하고 Mac의 Apple Vision으로 글자를 읽습니다. JSON 결과에서 화면 위치와 인식 신뢰도를 확인할 수 있습니다. 이미지가 필요하면 PNG를 저장합니다.

```bash
iphone-harness observe --limit 12 --json
iphone-harness call iphone_screenshot --output /tmp/iphone-screen.png
```

**앱 실행과 확인.** 실행 중인 백엔드에서 입력 형식을 확인합니다. 앱 실행 응답은 기기가 요청을 받았다는 의미입니다. 다음 단계로 가기 전에 기대한 화면이 떴는지 확인합니다.

```bash
iphone-harness describe iphone_launch_app
iphone-harness call iphone_launch_app \
  --args '{"app":"com.apple.Preferences","then":"elements"}'
```

**입력 보내기.** 먼저 기기가 제공하는 제어 서비스를 조회합니다. 좌표는 세로 화면 왼쪽 위가 `(0, 0)`인 0~1 상대값입니다. 글자로 탭할 때 여러 곳이 일치하면 탭할 순번을 지정합니다.

```bash
iphone-harness call iphone_capabilities --json
iphone-harness describe iphone_gesture
iphone-harness call iphone_tap_text --args '{"text":"일반","then":"elements"}'
```

| 범위 | 지원 기능 |
| --- | --- |
| 기기와 앱 | 상태 확인, USB ID로 대상 고정, 설치 앱 목록, 실행과 재시작 |
| 화면 | PNG 캡처, 글자 인식, 텍스트 등장·사라짐 확인 |
| 터치 | 탭, 연속 탭, 글자로 탭, 길게 누르기, 스와이프, 드래그, 최대 다섯 손가락 |
| 키보드와 버튼 | 미국식 배열 문자, 방향키 등 지정 키, 홈·잠금·볼륨·미디어 버튼 |
| 카메라와 마이크 | USB 앱 또는 Mac 연속성 기능으로 촬영·녹음·중지 |

입력에는 아이폰의 원격 디스플레이·HID 서비스가 필요합니다. 도구 응답에서 입력 전달 상태를 보고 화면을 다시 읽어 결과를 확인할 수 있습니다. 입력 코드는 빌드 검증을 마쳤으며 실기기 동작은 확인 전입니다.

**에이전트 연결.** MCP 클라이언트에 Rust 실행 파일의 절대 경로와 `mcp` 인자를 설정합니다. MCP와 CLI가 같은 잠금 경로를 씁니다. [설정 예시](README.md#control-loop)

## 카메라와 마이크

Xcode에서 [Media 앱](companion/README.md)을 아이폰에 설치합니다. 앱을 열어 필요한 iOS 권한을 허용하고 USB 제어를 켭니다. Mac 터미널에서 요청할 때 아이폰 화면에 표시된 세션 코드를 입력합니다.

```bash
iphone-harness media status
iphone-harness media photo --camera back --output photo.jpg
iphone-harness media audio --seconds 10 --output recording.m4a
iphone-harness media video --camera front --microphone --seconds 10 --output clip.mov
```

다른 터미널에서 `iphone-harness media stop`을 실행하면 녹화를 일찍 끝내고, 처음 명령이 파일을 저장합니다. 영상은 기본적으로 무음입니다. 촬영 상태는 아이폰 화면에 표시되며, USB 제어를 끄거나 앱을 벗어나면 촬영이 중단됩니다.

macOS 14 이상에서는 `--via continuity`로 Apple 연속성 카메라를 사용할 수 있습니다. `iphone-harness media status --via continuity`에서 인식과 권한 상태를 확인합니다. 이 경로는 후면 카메라와 마이크를 지원하며, 전면 카메라는 iOS Media 앱에서 선택합니다. 녹화를 일찍 끝내려면 `stop`에도 `--via continuity`를 붙입니다. [설정 안내](companion/README.md)

## 반복 실행

JSON 계획을 하나의 기기 연결에서 실행합니다. 앱 실행·재시작, 터치·입력, 대기와 정확한 화면 글자 확인을 순서대로 넣을 수 있습니다. 백엔드는 실행 전 단계의 형식을 검사하고 실패한 단계에서 멈춥니다. 화면 글자 조건은 아이폰의 표시 언어에 맞춥니다.

```bash
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

화면을 보며 다음 요청을 정하는 작업에는 JSON Lines 세션을 씁니다. 세션은 첫 USB 연결에 고정되며, 아이폰을 바꾸거나 다시 연결하면 중단됩니다.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"screen","tool":"iphone_list_elements","arguments":{"limit":12}}
JSONL
```

| 명령 | 용도 |
| --- | --- |
| `status --json` / `doctor` | 선택된 기기와 로컬 잠금 상태 확인 |
| `tools` / `describe <도구>` | 지원 도구와 JSON 입력 형식 확인 |
| `observe --filter <글자> --limit <개수>` | 필터에 맞는 화면 글자 확인 |
| `media <동작>` | Media 앱의 권한 확인, 촬영과 녹화 중지 |
| `call <도구> --args <JSON>` | 요청 한 건 실행. `--args -`로 표준 입력 사용 |
| `session` / `flow <파일>` | 연결 재사용과 미리 검증한 계획 실행 |
| `mcp` | 로컬 에이전트에 도구를 제공하고 같은 기기 잠금 사용 |

<details>
<summary>환경 변수</summary>

| 변수 | 용도 |
| --- | --- |
| `IPHONE_HARNESS_DEVICE` | 대상 USB 기기의 정확한 ID |
| `IPHONE_HARNESS_MODEL` | 선택적으로 검사할 모델 식별자 |
| `IPHONE_HARNESS_LOCK` | CLI 공용 잠금 경로 |

</details>

## 구현

[자체 Rust 백엔드](backend)가 기기 선택, USB 세션, 도구 입력 검증과 MCP를 담당합니다. 페어링된 Apple 서비스와 통신할 때는 [idevice 라이브러리](https://github.com/jkcoxson/idevice)를, 화면 글자 인식에는 [Apple Vision](https://developer.apple.com/documentation/vision/vnrecognizetextrequest)을 사용합니다. [에이전트 스킬](skills/iphone-harness/SKILL.md)과 [보안 문서](SECURITY.md)에서 운영 방법을 확인할 수 있습니다.

```bash
cargo test --locked --manifest-path backend/Cargo.toml
python3 -m unittest discover -s tests
python3 scripts/benchmark_session.py --requests 12 --rounds 3
```

벤치마크는 상태 호출 비용을 측정합니다. 유지 세션은 여러 요청에서 Rust 프로세스와 대상 기기를 재사용합니다. 화면 캡처·글자 인식·터치 반응 시간은 별도 측정 대상입니다. iOS 앱과 macOS 연속성 도우미는 Swift로 AVFoundation을 호출합니다.
