---
name: iphone-harness
description: 전용 아이폰을 조작해 앱 화면 읽기, 영화·교통 예매 준비, 쇼핑·장소 조회를 수행한다. CLI와 MCP 기능 조회, 아이폰 앱 설치 및 제어 상태 확인에 사용한다.
---

# iPhone Harness

자주 쓰는 앱 작업은 `iphone-harness flows`에서 미리 준비된 경로를 찾고 `iphone-harness flow <이름>`으로 실행한다. 저장 경로는 배치에서 결과 조건까지 확인한다. 최종 화면 요소가 필요하면 `--inspect`를 붙인다. [프로젝트 문서](../../README.md)에 CLI와 앱별 예시가 있다.

- 저장 경로에서 막히거나 경로가 없을 때 현재 화면을 확인한다. 버튼 텍스트와 `id`로 대상을 찾고, 동작 뒤에는 `then`이나 예정된 결과 요소로 확인한다. 동작의 전달 여부가 불확실하면 화면을 살핀 뒤 재시도한다.
- `iphone-harness status`로 전용 기기와 잠금을, `tools`와 `describe <도구>`로 기능과 입력 스키마를 조회한다.
- 한 번은 `iphone-harness call <도구>`, 연속 요청은 `iphone-harness session`을 쓴다. 예측 가능한 동작은 `iphone_batch`에 묶는다. 직접 `iphone` MCP를 쓰면 `iphone-harness lock <codex|claude>`를 잡고 끝날 때 해제한다. 앱 개발 도구는 `--developer`로 조회한다.
- 앱을 설치할 때는 `iphone-harness apps`에서 공식 App Store 페이지를 확인한다. 결제·주문 확정·삭제·발송·설정 변경은 실제 대상과 결과를 보여준 뒤 별도 확인한다. 인증 화면이 뜨면 사용자의 인증을 기다린다.
- 로그인에 계정이 필요하면 `iphone-harness vault list`의 별칭을 확인하고 `iphone-harness vault begin <별칭>`으로 사용자가 로그인하도록 인계한다. 금고 창 조작, 자격증명 요청·복사, 로그인 중 스크린샷·OCR·직접 MCP 호출을 금지한다. 사용자 로그인 후 `iphone-harness vault finish`에서 Mac 사용자 인증을 마친 뒤 재개한다.
