# 보안

## 계정 금고

`vault/`는 독립 실행형 Rust 앱입니다. macOS의 `~/Library/Application Support/iPhone Harness Vault/credentials.vault`에 서비스 별칭, 아이디와 비밀번호를 한 파일로 암호화해 저장합니다. 금고와 공용 앱 카탈로그는 따로 관리됩니다. 에이전트에 노출되는 별칭은 공용 앱 카탈로그에서 가져옵니다.

[libsodium의 Argon2id](https://doc.libsodium.org/password_hashing/default_phf)로 키를 파생합니다. 파일 버전 1의 설정은 256 MiB, 3회와 무작위 솔트입니다. 저장할 때마다 새 무작위 논스를 만들고 [XChaCha20-Poly1305](https://doc.libsodium.org/secret-key_cryptography/aead)로 헤더와 내용을 인증합니다. 복호화한 데이터는 인증 성공 후에만 읽습니다. 저장은 전용 디렉터리의 권한 0600 파일을 원자적으로 교체하며, 권한 0700 디렉터리와 동시 실행 잠금을 사용합니다.

마스터 암호문과 서비스 자격증명은 로컬 금고 창에 직접 입력합니다. 앱에는 비밀을 내보내는 CLI나 네트워크 API가 없습니다. 창이 포커스를 잃거나 90초 동안 입력이 없으면 잠기며, 앱이 관리하는 암호문·키·자격증명 버퍼를 해제 시 지웁니다. 암호화 파일과 강한 고유 마스터 암호문의 오프라인 사본을 각기 보관하세요. 마스터 암호문을 잃으면 복구할 수 없습니다.

잠금 해제 중에는 운영체제와 동일 사용자 권한을 가진 프로그램이 신뢰 경계에 포함됩니다. 감염된 Mac의 키로거, 화면 캡처나 메모리 접근은 이 앱이 차단할 수 없습니다. 암호화된 사본도 약한 마스터 암호문이면 오프라인 추측에 노출됩니다.

## 로그인 인계

`vault begin`은 공용 카탈로그의 앱을 열고 화면 결과를 반환하지 않습니다. 하네스와 연동된 도구는 작업 잠금을 지킵니다. 사용자가 아이폰에서 로그인하고 인증 화면을 닫은 뒤 `vault finish`에 필요한 [Mac 사용자 인증](https://developer.apple.com/documentation/localauthentication/lapolicy/deviceownerauthentication)을 완료합니다. 인증에 사용한 비밀은 Rust 금고의 저장·복호화에 쓰이지 않습니다.

작업 잠금은 협업 규약입니다. 같은 계정으로 데몬이나 MCP를 직접 호출할 수 있는 환경에서는 그 호출까지 운영체제 수준에서 차단하지 못합니다. 인계 중에는 해당 경로를 사용하지 마세요.

## 공개 전 검사

```bash
git config --local core.hooksPath .githooks
python3 security/audit_public.py --history
```

Git 훅은 스테이징한 파일과 푸시할 이력을 검사합니다. 실제 자격증명, 기기 식별자, 개인 경로, 화면 캡처와 암호화된 금고도 저장소 밖에 둡니다. 훅은 알려진 패턴을 탐지하며, 공개 전에는 전체 이력과 GitHub의 이슈·PR·릴리스 등 별도 공간을 확인해야 합니다. 이미 저장소에 들어간 비밀은 파일을 삭제해도 이력에 남을 수 있습니다. [GitHub의 민감한 데이터 삭제 안내](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository)

포함된 업스트림 소스는 공식 v0.6.1 트리의 파일 경로, 권한 및 Git 객체 해시와 대조합니다. 이 디렉터리에 파일을 추가하거나 내용을 수정하면 공개 검사가 중단됩니다. 업스트림을 갱신할 때는 공식 트리를 확인한 뒤 `security/audit_public.py`의 고정값을 갱신합니다. 호환 수정은 `patches/`에서 관리하며 로컬 빌드에 적용할 수 있습니다.

v0.6.1의 원본 `Cargo.lock`은 `chrono` 유지보수 중단과 `pin-project-lite` 0.2.17 버전 철회 경고를 받았습니다. [RustSec의 chrono 공지](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
