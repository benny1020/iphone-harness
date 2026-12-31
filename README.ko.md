<h1 align="center">iPhone Harness</h1>

<p align="center"><strong>실제 아이폰의 화면을 읽고, 조작하고, 결과를 확인하는 하네스</strong></p>

<p align="center">
  <a href="README.md">English</a> · <b>한국어</b><br />
  <a href="#빠른-시작">빠른 시작</a> · <a href="#화면-조작">화면 조작</a> · <a href="#반복-실행">반복 실행</a> · <a href="#명령어">명령어</a>
</p>

iPhone Harness는 에이전트와 스크립트를 위한 로컬 CLI입니다. 접근성 요소로 화면을 읽고, 현재 설치된 도구와 입력 형식을 찾고, 대상 기기를 확인해 조작합니다. 화면을 보며 판단하는 작업에는 유지 세션을, 순서가 정해진 작업에는 JSON 흐름을 씁니다.

## 빠른 시작

macOS 또는 Linux의 Python 3.9 이상과 [iphone-control 데몬](https://github.com/Derrors/iphone-control#quick-start)에 페어링된 실제 iPhone이 필요합니다. 아래 예제는 업스트림 실행 파일이 `~/.local/bin`에 설치된 경우입니다. 다른 경로에 설치했다면 `IPHONE_HARNESS_BACKEND`를 지정합니다.

```bash
git clone https://github.com/benny1020/iphone-harness.git
cd iphone-harness
export PATH="$PWD/bin:$PATH"

iphone-harness status --json
iphone-harness tools
iphone-harness observe --limit 20
```

기본 설정에서는 연결된 기기 중 제어 대상으로 선택된 한 대에 접근합니다. 여러 대가 연결돼 있다면 데몬에서 선택된 기기의 정확한 식별자를 `IPHONE_HARNESS_DEVICE`에 지정합니다. 페어링이나 연결에 문제가 있으면 `iphone-harness doctor`를 실행합니다.

## 화면 조작

```mermaid
flowchart LR
    A[에이전트 또는 스크립트] --> B[CLI / JSON Lines 세션]
    B --> C[기기 확인과 공용 잠금]
    C --> D[iphone-control 데몬]
    D --> E[연결된 iPhone]
    E -->|화면 요소 또는 스크린샷| A
```

**읽기.** 필요한 접근성 요소만 가져옵니다. 유형이나 레이블을 알고 있으면 필터를 사용합니다. 텍스트가 없는 화면이나 팝업이 겹친 화면은 스크린샷을 확인합니다.

```bash
iphone-harness observe --filter Button --limit 12 --json
iphone-harness call iphone_screenshot --output /tmp/iphone-screen.jpg
```

**조작.** 현재 설치된 도구의 입력 형식을 확인합니다. 해당 요소의 식별자와 정확한 레이블을 우선 사용합니다. 아래 예제는 기본 설정 앱을 열고 화면이 안정되면 요소를 반환합니다.

```bash
iphone-harness describe iphone_launch_app
iphone-harness call iphone_launch_app \
  --args '{"app":"com.apple.Preferences","then":"elements"}'
```

**확인.** 반환된 화면을 확인하거나 예상한 요소가 뜰 때까지 기다립니다. 입력 전달 여부가 확실하지 않으면 같은 입력을 다시 보내기 전에 화면을 확인합니다. 기기와 데이터 보호 범위는 [보안 문서](SECURITY.md)에 있습니다.

## 반복 실행

순서가 정해진 작업은 JSON 파일에 넣어 한 번의 배치로 실행합니다. 현재 앱이 예상 밖으로 바뀌면 남은 단계를 중단하도록 설정하며, 요청 시 마지막 화면 요소를 반환합니다. 데몬은 실행 전에 단계별 입력을 검사합니다.

```bash
iphone-harness flow examples/open-settings.json --dry-run
iphone-harness flow examples/open-settings.json --inspect --json
```

[기본 예제](examples/open-settings.json)는 설정 앱의 번들 ID를 사용합니다. 화면 요소를 조건으로 쓰는 경우 기기의 표시 언어에 맞춰 정확한 레이블을 지정합니다. `--dry-run`은 아이폰에 연결하기 전에 실행할 배치 내용을 출력합니다.

화면을 보며 판단하는 일은 하나의 JSON Lines 세션으로 이어갈 수 있습니다. 응답에는 요청 ID, 소요 시간, MCP 결과가 들어갑니다. 세션은 첫 기기 접근에서 잠금을 잡고, 대상이 바뀌거나 도구 오류·불확실한 전달이 발생하면 중단합니다.

```bash
iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"buttons","tool":"iphone_list_elements","arguments":{"filter":"Button","limit":12}}
JSONL
```

## 명령어

| 명령 | 용도 |
| --- | --- |
| `status --json` / `doctor` | 대상 기기와 잠금 확인, 데몬 연결 진단 |
| `tools` / `describe <도구>` | 설치된 도구 목록과 입력 형식 조회 |
| `observe --filter <텍스트> --limit <개수>` | 필요한 접근성 요소만 읽기 |
| `call <도구> --args <JSON>` | 도구 한 건 호출. `--args -`로 표준 입력에서 JSON 읽기 |
| `session` | 여러 JSON Lines 요청에서 같은 MCP 연결 사용 |
| `flow <파일> --inspect` | 사용자 JSON 작업을 배치로 실행하고 최종 화면 읽기 |
| `lock <이름>` / `unlock <이름>` | MCP를 직접 사용할 때 공용 잠금 확보와 해제 |

<details>
<summary>환경 변수</summary>

| 변수 | 용도 |
| --- | --- |
| `IPHONE_HARNESS_DEVICE` | 데몬이 제어 중인 대상 기기의 정확한 식별자 |
| `IPHONE_HARNESS_MODEL` | 필요할 때 제한할 기기 모델 식별자 |
| `IPHONE_HARNESS_BACKEND` | 실행 파일. 기본값은 `~/.local/bin/iphone-control` |
| `IPHONE_HARNESS_SOCKET` | 데몬 소켓. 기본값은 `~/.local/share/iphone-control/ctl.sock` |
| `IPHONE_HARNESS_LOCK` | 공용 잠금 경로. 기본값은 소켓 경로 뒤에 `.harness-lock`을 붙인 경로 |

</details>

## 에이전트 연결

저장소 루트에서 CLI와 [에이전트 스킬](skills/iphone-harness/SKILL.md)을 연결합니다. `~/.local/bin`을 PATH에 추가합니다.

```bash
mkdir -p ~/.local/bin ~/.codex/skills ~/.claude/skills
ln -s "$PWD/bin/iphone-harness" ~/.local/bin/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.codex/skills/iphone-harness
ln -s "$PWD/skills/iphone-harness" ~/.claude/skills/iphone-harness
```

## 빌드와 성능 측정

[upstream/iphone-control](upstream/iphone-control)에 원본 [Derrors/iphone-control v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1) 소스와 [MIT 라이선스](upstream/iphone-control/LICENSE)가 포함돼 있습니다. Python CLI는 별도 패키지 없이 데몬의 MCP에 연결합니다.

```bash
cargo build --release --locked --manifest-path upstream/iphone-control/Cargo.toml -p iphone-control
export IPHONE_HARNESS_BACKEND="$PWD/upstream/iphone-control/target/release/iphone-control"
"$IPHONE_HARNESS_BACKEND" --version
python3 -m unittest discover -s tests
python3 scripts/benchmark_session.py --requests 12 --rounds 3
```

연결된 iPhone에서 상태 조회 12건을 세 번 측정했습니다. 중앙값은 개별 호출 **534ms**, 유지 세션 **118ms**였습니다. 상태 조회와 연결에 걸린 시간입니다. [SE3 호환 패치](patches/iphone-control-v0.6.1-se3.patch)는 이 기종에서 필요할 때 로컬 빌드 전에 적용합니다.
