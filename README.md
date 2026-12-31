# iPhone Harness

Codex와 Claude Code가 전용 아이폰에서 앱을 조작하는 로컬 CLI입니다. 화면과 입력은 이미 설치된 [iphone-control](https://github.com/Derrors/iphone-control) 데몬에 맡기고, CLI가 기능 조회·기기 확인·협업 잠금·연속 호출을 관리합니다. Python 3.9 이상에서 추가 패키지 없이 실행합니다.

## 빠른 시작

```bash
bin/iphone-harness status
bin/iphone-harness tools
bin/iphone-harness tools --developer --json
bin/iphone-harness describe iphone_tap_element
bin/iphone-harness call iphone_list_elements --args '{"limit":25}' --json
bin/iphone-harness call iphone_screenshot --output /tmp/iphone-screen.jpg
bin/iphone-harness apps
bin/iphone-harness store cgv
bin/iphone-harness launch cgv
```

`store`는 목록에 있는 공식 App Store 페이지를 열고, `launch`는 설치된 앱을 번들 ID로 엽니다. 설치 버튼과 완료 상태는 App Store 화면에서 확인합니다. 앱이나 MCP 버전이 바뀌면 `tools`와 `describe`의 현재 스키마를 기준으로 합니다.

## 반복·연속 작업

자주 쓰는 경로는 `iphone-harness flows`에서 찾고 `iphone-harness flow <이름>`으로 실행합니다. 지원 경로의 URL, 버튼과 결과 조건은 `flows.json`에 미리 정의합니다. 한 번의 배치에서 앱을 열고 예상 결과 요소를 확인하며, `--inspect`를 붙이면 최종 화면 요소도 돌려줍니다. 앱이 바뀌거나 시스템 안내창이 가로막으면 남은 단계가 중단됩니다.

```bash
iphone-harness flow cgv-web-showtimes --json
```

위 경로는 CGV의 [공식 극장별 예매 페이지](https://cgv.co.kr/cnm/movieBook/cinema)를 바로 열며, 결과 확인 조건은 `극장별 예매`입니다.

```bash
bin/iphone-harness session <<'JSONL'
{"id":"state","tool":"iphone_status"}
{"id":"screen","tool":"iphone_list_elements","arguments":{"limit":25}}
{"id":"capture","tool":"iphone_screenshot","output":"/tmp/iphone-capture.jpg"}
JSONL
```

`session`은 JSONL 요청을 같은 MCP 연결에서 순서대로 실행합니다. 응답마다 `id`, `result`, `elapsed_ms`가 나옵니다. 오류가 발생하면 다음 요청을 실행하지 않고 연결과 잠금을 정리합니다. 개별 `call`은 도구 전체 목록을 다시 받지 않습니다. 화면이 예측 가능한 연속 입력은 MCP의 `iphone_batch`, 화면을 보고 다음 행동을 결정해야 하는 작업은 유지되는 `session`이나 직접 MCP를 사용합니다. 조작 직후 읽기는 `then`으로 한 번에 요청할 수 있습니다.

맥미니에서 연결된 SE3에 `iphone_status` 12건을 보내는 실험을 3회 반복했습니다. 전체 소요 시간 중앙값은 기존 개별 CLI 0.493초, 새 개별 CLI 0.490초, 새 유지 세션 0.088초였습니다.

기기 조작 전 대상 모델이 한 대만 제어 중인지 검사합니다. `session`은 첫 조작에서 잡은 잠금을 표준 입력 종료까지 유지합니다. 이웃에 기존 `iphone-control` 작업 폴더가 있으면 코레일 감시와 같은 잠금을 씁니다. 직접 MCP를 쓸 때는 `iphone-harness lock codex` 또는 `iphone-harness lock claude`로 잡고, 끝나면 `unlock`을 호출합니다. `sent` 또는 `unknown`으로 끝난 조작은 화면을 확인한 뒤 재시도합니다.

## 서비스별 계정 금고

별도 Rust 앱이 서비스별 아이디와 비밀번호를 이 Mac의 암호화 파일에 저장합니다. 처음 열면 마스터 암호문을 만들고 서비스 별칭으로 계정을 등록합니다.

```bash
cargo install --path vault --locked
iphone-harness-vault
```

에이전트는 `iphone-harness vault list`에서 서비스 별칭을 찾고 `iphone-harness vault begin naver`로 해당 앱을 엽니다. 이 명령은 로그인 인계 동안 하네스의 화면 조회와 조작을 잠급니다. 사용자가 금고 창에서 계정을 확인해 아이폰에서 직접 로그인합니다. 이후 로그인 화면을 닫고 `iphone-harness vault finish`에서 Mac 사용자 인증을 완료하면 작업을 재개할 수 있습니다. `vault status`로 인계 상태를 확인합니다.

금고 데이터 위치와 공개 전 검사는 [보안 문서](SECURITY.md)를 참고하세요.

## 앱에서 맡길 수 있는 일

| 앱 | 수행 범위 |
| --- | --- |
| CGV | 날짜·극장별 상영시간, 잔여석, 가격 비교와 예매 화면 준비 |
| 메가박스·롯데시네마 | 상영관과 잔여석 비교, 예매 화면 준비 |
| T 멤버십 | 영화 및 제휴처 멤버십 할인 확인 |
| 쿠팡 | 상품·옵션·단가·도착일 비교와 사용자가 요청한 장바구니 준비 |
| 네이버 | 장소·영업시간·예약 가능 시간 조회 |
| 네이버 지도 | 장소 위치, 길찾기와 이동 시간 확인 |
| 코레일+ | 기존 취소표 감시 및 예약 흐름과 공용 잠금 사용 |

결제, 주문 확정, 앱·데이터 삭제, 메시지 전송, 계정·권한 변경은 선택 내용과 결과를 보여준 뒤 별도 확인을 받습니다. 로그인 또는 생체 인증이 뜨면 사용자 인증을 기다립니다. 기기 암호는 데몬 등록 기능을 사용합니다. 이 저장소에는 암호, 세션, 로그, 캡처를 저장할 필요가 없습니다.

## 설정과 검증

- 어디서든 실행하려면 `bin/iphone-harness`의 절대 경로를 `~/.local/bin/iphone-harness`에 연결합니다. 에이전트가 문서를 자동으로 찾게 하려면 `skills/iphone-harness` 폴더를 `~/.codex/skills`와 `~/.claude/skills`에 연결합니다.
- 기본 대상 모델은 `iPhone14,6`입니다. `IPHONE_HARNESS_MODEL`, `IPHONE_HARNESS_BACKEND`, `IPHONE_HARNESS_SOCKET`, `IPHONE_HARNESS_LOCK`으로 모델과 설치 환경을 지정할 수 있습니다.
- Codex·Claude Code 공용 [스킬](skills/iphone-harness/SKILL.md)이 기능 조회, 화면 우선 확인, 협업 잠금 사용법을 안내합니다.
- 한국어 Touch ID의 ‘암호 사용’과 SE3 홈 버튼 순서가 필요한 환경은 [v0.6.1 패치](patches/iphone-control-v0.6.1-se3.patch)를 [업스트림 v0.6.1](https://github.com/Derrors/iphone-control/tree/v0.6.1) 작업 트리에 적용할 수 있습니다. 패치의 원본 코드는 [업스트림 MIT 라이선스](patches/LICENSE.iphone-control)를 따릅니다.
- `python3 -m unittest discover -s tests`로 기기 검증, 요청 처리, 세션 중단 및 정리를 확인합니다. 설치된 기능은 `tools --developer`에서 조회합니다.
