<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>브라우저, Rust CLI, MCP에서 실제 아이폰을 조종합니다.</strong></p>

<p align="center">
  <a href="README.md">English</a> · <b>한국어</b><br>
  <a href="#시작하기">시작하기</a> · <a href="#지원-기능">지원 기능</a> · <a href="#사용-예시">사용 예시</a> · <a href="#mcp-연결">MCP</a>
</p>

<p align="center">
  <img src="docs/studio-demo.gif" alt="Studio에서 샘플 메모 앱을 열고 글자를 입력한 뒤 화면 글자를 읽는 데모" width="1080"><br>
  <sub>샘플 화면으로 실행한 Studio 데모입니다.</sub>
</p>

## 시작하기

Mac에서 Rust 1.89 이상과 Xcode Command Line Tools로 빌드합니다.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
cargo build --release --locked --manifest-path backend/Cargo.toml
export PATH="$PWD/backend/target/release:$PATH"

iphone-harness studio --demo
```

터미널에 표시된 로컬 링크를 열면 아이폰 없이 데모를 쓸 수 있습니다. 실제 아이폰을 쓰려면 USB로 연결해 컴퓨터 신뢰를 승인하고 개발자 모드를 켠 뒤 `iphone-harness studio`를 실행합니다. 연결 상태는 `iphone-harness status --json`으로 확인합니다.

## 지원 기능

표에 별도 CLI 명령이 적힌 항목을 제외하고 도구는 CLI와 MCP에서 같이 쓸 수 있습니다. `iphone-harness tools`와 `iphone-harness describe <도구>`로 입력 형식을 확인합니다. 연결된 아이폰이 제공하는 서비스는 `iphone-harness call iphone_capabilities`로 조회합니다.

| 범위 | 할 수 있는 일 | 명령·도구 |
| --- | --- | --- |
| Studio | 브라우저에서 USB 화면 보기, 탭·길게 누르기·드래그, 앱 열기, 입력, 버튼, 화면 글자 읽기, PNG 저장 | `studio` |
| 기기 | USB 기기 목록, 기기 고정, 모델·iOS 확인, 기기가 제공하는 배터리·저장공간 조회 | `status`, `iphone_list_devices`, `iphone_device_details`, `iphone_capabilities` |
| 화면 | 전체·일부 영역 PNG 캡처, 화면 글자·위치·신뢰도, 글자가 나타나거나 사라질 때까지 대기 | `iphone_screenshot`, `observe`, `iphone_list_elements`, `iphone_wait_for` |
| 터치 | 탭·연속 탭, 길게 누르기, 스와이프, 드래그, 최대 다섯 손가락, 글자로 탭, 글자를 찾을 때까지 스크롤 | `iphone_tap`, `iphone_gesture`, `iphone_tap_text`, `iphone_scroll_to_text` |
| 버튼·키보드 | 홈·잠금·볼륨·미디어 버튼, 미국식 배열 문자, Return·Backspace·Tab·방향키 | `iphone_press_button`, `iphone_press_key`, `iphone_type_text` |
| 회전 | 왼쪽·오른쪽으로 90도 회전 요청, 기기가 반환한 방향과 회전 잠금 확인 | `iphone_rotate` |
| 앱·링크 | 설치 목록, 번들 ID로 실행·재시작, Xcode devicectl로 서명된 앱 설치·제거·종료·링크 열기 | `iphone_list_apps`, `iphone_launch_app`, `app install/remove/stop/open` |
| 자동화 | 사전 검증한 JSON 흐름, 한 연결에서 연속 실행, 지원 동작 직후 화면 확인 | `flow`, `session`, `iphone_batch`, `mcp` |
| 화면 기록 | 연속 USB 스크린샷을 짧은 GIF로 저장 | `record` |
| 카메라·마이크 | 사진, 음성·영상 녹화, 녹화 중지. USB 앱에서 전면·후면 선택, Mac 연속성은 후면 지원 | `media status/photo/audio/video/stop` |

터치는 세로 화면의 0~1 상대 좌표를 씁니다. PNG 잘라내기는 원본 왼쪽 위부터 픽셀로 지정합니다. 화면 글자 인식과 연속성 카메라에는 macOS가 필요합니다. 터치·회전은 기기가 제공하는 CoreDevice 서비스에 따라 동작합니다. `app` 명령에는 devicectl이 포함된 전체 Xcode가 필요합니다. [Apple 기기 도구](https://developer.apple.com/documentation/xcode/interacting-with-devices-using-the-command-line)

Studio는 로컬 주소에서만 열리고 터미널에 표시된 세션 링크를 사용합니다. 탭이 숨겨지면 화면 조회를 멈추며, 이전과 같은 화면은 이미지 본문을 다시 보내지 않습니다. 브라우저와 CLI, MCP가 같은 기기 잠금을 씁니다. [보안 문서](SECURITY.md)

## 사용 예시

### 화면에서 글자 찾기

```bash
iphone-harness observe --limit 12
iphone-harness call iphone_scroll_to_text \
  --args '{"text":"일반","direction":"down","max_swipes":4}'
iphone-harness call iphone_tap_text --args '{"text":"일반","then":"elements"}'
```

아이폰에 표시된 글자 그대로 입력합니다. 글자를 찾거나 화면이 바뀌지 않거나 스와이프 한도에 도달하면 멈춥니다. 하나만 일치할 때 바로 탭하려면 `"tap":true`를 추가합니다.

### 캡처와 반복 실행

```bash
iphone-harness call iphone_screenshot --output screen.png
iphone-harness record --seconds 6 --fps 3 --output screen-demo.gif
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

GIF 기록 중에는 USB 잠금을 유지합니다. 기록할 장면은 아이폰에서 직접 조작합니다. 프레임 속도는 기기의 화면 캡처 응답에 따라 달라집니다. 흐름은 모든 단계를 사전 검증하고 실패하면 멈춥니다.

### 앱과 링크

```bash
iphone-harness app install ./Sample.app
iphone-harness app open https://example.com
iphone-harness app stop com.example.Sample
iphone-harness app remove com.example.Sample --confirm
```

앱을 제거하면 로컬 데이터도 삭제됩니다. `app` 명령은 지정된 신뢰 USB 기기에서 실행되고 서명과 설치 확인은 Xcode가 담당합니다.

### 카메라·마이크

```bash
iphone-harness media status --via continuity
iphone-harness media photo --camera back --output photo.jpg
iphone-harness media audio --seconds 10 --output clip.m4a
iphone-harness media video --camera front --microphone --seconds 10 --output clip.mov
iphone-harness media stop
```

USB 촬영에는 개발용 서명으로 설치한 iOS 앱, 전면 실행, 미디어 권한과 터미널에 입력하는 8자리 코드가 필요합니다. macOS 14 이상 연속성 경로는 촬영과 중지 명령에 `--via continuity`를 붙입니다. [미디어 설정](companion/README.md)

## MCP 연결

MCP 클라이언트에 Rust 실행 파일의 절대 경로와 `mcp` 인자를 설정합니다. [설정 예시](README.md#connect-an-agent)

여러 기기가 연결되면 `IPHONE_HARNESS_DEVICE`에 정확한 USB ID를 지정합니다. `IPHONE_HARNESS_MODEL`로 모델을 검사할 수 있고, `IPHONE_HARNESS_LOCK`으로 로컬 클라이언트가 쓰는 잠금 경로를 공유합니다.

## 구현과 검증

Rust 실행 파일이 USB 연결, 도구, Studio 서버와 캡처를 처리합니다. 페어링된 통신에는 [idevice](https://idevice.wiki/docs/service-reference/connection/coredevice-proxy/), Apple Vision·AVFoundation 연결에는 Objective-C·Swift를 씁니다. Studio 화면은 실행 파일에 포함된 HTML·CSS·JavaScript입니다.

[GitHub Actions](https://github.com/benny1020/iphone-harness/actions)에서 Rust 실행 파일과 미서명 iOS 앱을 빌드합니다. 실제 iPhone SE에서 USB 상태 조회와 화면 캡처를 확인했으며, Studio 데모는 샘플 상태로 브라우저 조작을 검증합니다. 새 입력·회전·GIF 기록·앱 관리 경로의 실기기 검증은 빌드 검증과 별개입니다.
