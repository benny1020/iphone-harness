import Foundation
import LocalAuthentication

let context = LAContext()
context.touchIDAuthenticationAllowableReuseDuration = 0
context.localizedCancelTitle = "잠금 유지"
let policy: LAPolicy = .deviceOwnerAuthentication
guard context.canEvaluatePolicy(policy, error: nil) else { exit(1) }
if CommandLine.arguments.dropFirst().elementsEqual(["--probe"]) { exit(0) }
guard CommandLine.arguments.count == 1 else { exit(2) }

context.evaluatePolicy(policy, localizedReason: "아이폰 로그인 화면을 닫은 뒤 조작을 재개합니다.") {
    authorized, _ in
    exit(authorized ? 0 : 1)
}
RunLoop.main.run()
