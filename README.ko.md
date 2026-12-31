<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>AI 에이전트가 실제 아이폰을 다루는 로컬 커넥터</strong></p>

<p align="center">
  준비된 경로로 앱을 조작하고 결과를 확인합니다. 로그인은 아이폰을 가진 사용자에게 인계합니다.
</p>

<p align="center">
  <a href="README.md">English</a> · <b>한국어</b><br />
  <a href="#빠른-시작">빠른 시작</a> · <a href="#동작-구조">동작 구조</a> · <a href="#명령어">명령어</a> · <a href="#로그인-인계">로그인</a>
</p>

## 빠른 시작

Python 3.9 이상이 설치된 Mac과 [iphone-control 데몬](https://github.com/Derrors/iphone-control#quick-start)에 연결된 iPhone이 필요합니다. 업스트림 설치 안내에 따라 기기를 페어링하고 서비스를 시작합니다.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
./bin/iphone-harness status
./bin/iphone-harness flows
```

기본 대상은 iPhone SE 3세대(`iPhone14,6`)입니다. 다른 모델은 `iphone-control devices`에서 모델 식별자를 확인한 뒤 `IPHONE_HARNESS_MODEL`을 지정합니다. 연결에 문제가 있으면 `./bin/iphone-harness doctor`를 실행합니다.

기본 제공 경로를 써보세요. CGV 공식 페이지를 열고 `극장별 예매`가 화면에 나타나면 원하는 페이지에 도착한 것으로 확인합니다.

```bash
./bin/iphone-harness flow cgv-web-showtimes --json
```

## 동작 구조

```mermaid
flowchart LR
    A[Codex / Claude Code] --> B[iPhone Harness CLI]
    C[앱 카탈로그와 작업 경로] --> B
    B --> D[기기 확인과 공용 잠금]
    D --> E[iphone-control MCP와 데몬]
    E --> F[연결된 iPhone]
```

Python CLI는 현재 MCP의 도구를 조회합니다. 화면을 읽거나 조작하기 전에 지정한 모델 한 대만 연결되어 제어 대상으로 선택됐는지 확인합니다. 같은 잠금을 쓰는 에이전트끼리는 순서대로 접근합니다. 화면 읽기, 입력, 앱 실행은 업스트림 Rust 데몬이 맡습니다. 데몬 원본 소스는 [upstream/iphone-control](upstream/iphone-control)에 그대로 포함돼 있습니다.

| 기능 | 사용 방법 |
| --- | --- |
| **준비된 작업 경로** | `flows`로 목록을 확인하고 `flow <이름>`으로 실행합니다. 작업을 묶어 실행하고 예상 결과를 확인합니다. 최종 화면 요소가 필요하면 `--inspect`를 붙입니다. |
| **도구와 입력 확인** | `tools`로 현재 기능을 찾고 `describe <도구>`로 입력 형식을 확인합니다. |
| **유지 세션** | `session`은 여러 JSON Lines 요청을 같은 MCP 연결에서 실행합니다. 첫 오류에서 중단하고 확보한 잠금을 정리합니다. |
| **앱 카탈로그** | `launch <별칭>`은 설치된 앱을 번들 ID로 열고 `store <별칭>`은 설치에 필요한 App Store 페이지를 엽니다. |
| **로그인 인계** | `vault begin <별칭>`은 앱을 열고 사용자가 로그인하는 동안 하네스의 화면 접근을 일시 정지합니다. |

연결된 iPhone SE에서 읽기 전용 상태 요청 12건을 세 번 측정했습니다. 중앙값은 개별 CLI 호출 **554ms**, 연결을 유지한 세션 **128ms**였습니다. 상태 조회와 연결에 걸린 시간이며, 화면 조회와 앱 조작 시간은 작업마다 달라집니다.

## 앱 카탈로그

| 별칭 | 요청 예시 |
| --- | --- |
| `cgv`, `megabox`, `lotte-cinema` | 상영시간을 비교하고 예매 화면까지 준비 |
| `t-membership` | 영화관 제휴 할인과 멤버십 혜택 확인 |
| `coupang` | 상품, 가격과 배송 옵션 비교 |
| `naver`, `naver-map` | 장소와 영업시간 조회, 이동 경로 확인 |

별칭은 [apps.json](apps.json), 작업 경로는 [flows.json](flows.json)에 정의합니다. 현재 기본 제공 경로는 `cgv-web-showtimes`입니다. 다른 앱 작업은 그때 표시되는 화면을 확인하며 진행합니다.

## 명령어

저장소 루트에서 `bin/`을 현재 셸의 PATH에 추가해 아래 예제를 실행합니다.

```bash
export PATH="$PWD/bin:$PATH"
iphone-harness tools
iphone-harness describe iphone_tap_element
iphone-harness call iphone_list_elements --args '{"limit":25}' --json
```

연속 요청은 `session`으로 묶습니다. 각 응답에는 요청 ID, 결과와 소요 시간이 담깁니다.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"screen","tool":"iphone_list_elements","arguments":{"limit":25}}
JSONL
```

| 명령 | 용도 |
| --- | --- |
| `status` / `doctor` | 기기와 잠금 확인, 데몬 진단 |
| `tools --developer` | 사용자가 명시적으로 켠 개발자 도구까지 조회 |
| `apps --json` | 스크립트에서 앱 카탈로그 읽기 |
| `lock <이름>` / `unlock <이름>` | MCP 직접 호출 중 공용 잠금 사용 |
| `vault list` / `vault status` | 서비스 별칭과 로그인 인계 상태 확인 |

<details>
<summary>환경 변수</summary>

| 변수 | 용도 |
| --- | --- |
| `IPHONE_HARNESS_MODEL` | 대상 기기의 모델 식별자 |
| `IPHONE_HARNESS_BACKEND` | 업스트림 실행 파일 경로. 기본값은 `~/.local/bin/iphone-control` |
| `IPHONE_HARNESS_SOCKET` | 데몬 소켓. 기본값은 `~/.local/share/iphone-control/ctl.sock` |
| `IPHONE_HARNESS_LOCK` | 공용 잠금 경로. 같은 기기를 다루는 클라이언트에서 같은 경로를 사용 |

</details>

## 로그인 인계

독립형 Rust 금고가 계정 정보를 Mac의 암호화 파일에 저장합니다. Rust 1.89 이상과 Xcode Command Line Tools가 설치된 Mac에서 빌드합니다. 금고를 열어 마스터 암호문을 설정하고 계정을 등록합니다.

```bash
cargo install --path vault --locked
iphone-harness-vault
```

1. 에이전트가 서비스 별칭으로 `iphone-harness vault begin naver`를 실행합니다.
2. 사용자가 금고 창에서 계정 정보를 확인하고 아이폰에서 직접 로그인합니다.
3. 로그인 화면을 닫고 `iphone-harness vault finish`에서 Mac 인증을 마치면 조작을 재개합니다.

작업 잠금은 같은 규약을 사용하는 클라이언트에 적용됩니다. 저장 방식과 신뢰 경계는 [보안 문서](SECURITY.md)에 있습니다.

## Codex 및 Claude Code 연결

저장소 루트에서 CLI와 [에이전트 스킬](skills/iphone-harness/SKILL.md)을 연결합니다. `~/.local/bin`을 PATH에 포함하세요.

```bash
mkdir -p ~/.local/bin ~/.codex/skills ~/.claude/skills
ln -s "$PWD/bin/iphone-harness" ~/.local/bin/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.codex/skills/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.claude/skills/iphone-harness
```

“영화 상영시간을 비교하고 예매 직전까지 준비해줘”처럼 요청해 보세요. 스킬에 준비된 경로를 쓰는 시점, 화면 확인, 로그인 인계와 사용자 승인이 필요한 상황을 정리했습니다.

## 아이폰 제어기 소스 빌드

일반 `git clone`으로 [iphone-control v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1) 원본 소스와 라이선스 파일이 함께 내려옵니다. Rust와 Xcode Command Line Tools를 설치한 Mac에서 저장소 루트 기준으로 빌드합니다.

```bash
cargo build --release --locked --manifest-path upstream/iphone-control/Cargo.toml -p iphone-control
export IPHONE_HARNESS_BACKEND="$PWD/upstream/iphone-control/target/release/iphone-control"
"$IPHONE_HARNESS_BACKEND" --version
```

[업스트림 초기 설정](https://github.com/Derrors/iphone-control/tree/v0.6.1#quick-start)에 따라 빌드한 실행 파일로 데몬을 설정합니다. 별도 소켓을 쓰는 경우 `IPHONE_HARNESS_SOCKET`을 해당 경로로 지정합니다.

한국어 Touch ID와 SE3 홈 버튼 수정이 필요한 환경에서는 빌드 전에 로컬에서 호환 패치를 적용합니다.

```bash
git apply --directory=upstream/iphone-control patches/iphone-control-v0.6.1-se3.patch
```

## 개발

| 경로 | 구성 |
| --- | --- |
| [bin/iphone-harness](bin/iphone-harness) | Python CLI, 대상 기기 확인, MCP 세션과 잠금 |
| [apps.json](apps.json) · [flows.json](flows.json) | 앱 별칭과 준비된 경로 |
| [skills/iphone-harness](skills/iphone-harness) | Codex와 Claude Code 공용 스킬 |
| [upstream/iphone-control](upstream/iphone-control) | 그대로 가져온 v0.6.1 기기 제어 소스 |
| [vault/](vault) · [security/](security) | Rust 금고, 로그인 인계 확인, 공개 검사 |
| [patches/](patches) | 한국어 Touch ID와 SE3 홈 버튼 동작을 위한 v0.6.1 호환 패치 |

```bash
python3 -m unittest discover -s tests
cargo test --locked --manifest-path vault/Cargo.toml
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

기기 제어 백엔드는 [Derrors/iphone-control](https://github.com/Derrors/iphone-control)을 사용합니다. 호환 패치는 [v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1)을 대상으로 하며 [업스트림 MIT 라이선스](patches/LICENSE.iphone-control)를 함께 제공합니다.
