import AVFoundation
import CoreAudio
import Foundation

private struct Command: Decodable {
    let operation: Operation
    let path: String
    let seconds: Int
    let microphone: Bool
}

private struct Devices {
    let cameras = AVCaptureDevice.DiscoverySession(
        deviceTypes: [.continuityCamera, .external], mediaType: .video, position: .unspecified
    ).devices.filter(\.isContinuityCamera)
    let microphones = AVCaptureDevice.DiscoverySession(
        deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified
    ).devices.filter {
        $0.transportType == Int32(kAudioDeviceTransportTypeContinuityCaptureWired)
        || $0.transportType == Int32(kAudioDeviceTransportTypeContinuityCaptureWireless)
    }
}

@main
private struct ContinuityCapture {
    static func main() {
        let devices = Devices()
        switch CommandLine.arguments.dropFirst().first {
        case "status":
            let response = [
                "camera_available": devices.cameras.count == 1,
                "microphone_available": devices.microphones.count == 1,
                "camera_allowed": AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
                "microphone_allowed": AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
            ]
            if let data = try? JSONSerialization.data(withJSONObject: response) {
                FileHandle.standardOutput.write(data)
            }
        case "capture":
            guard let line = readLine(),
                  let request = try? JSONDecoder().decode(Command.self, from: Data(line.utf8)),
                  [.photo, .audio, .video].contains(request.operation),
                  (1...120).contains(request.seconds) else {
                fail("Invalid Continuity capture request.")
            }
            launch(request, devices: devices)
            dispatchMain()
        default:
            fail("Use status or capture.")
        }
    }

    private static func launch(_ request: Command, devices: Devices) {
        let needsCamera = request.operation != .audio
        let needsMic = request.operation == .audio || request.microphone
        guard (!needsCamera || devices.cameras.count == 1),
              (!needsMic || devices.microphones.count == 1) else {
            fail("macOS must expose exactly one iPhone source for each requested sensor.")
        }
        let permissionTypes: [AVMediaType] = (needsCamera ? [.video] : []) + (needsMic ? [.audio] : [])
        authorize(ArraySlice(permissionTypes)) { allowed in
            guard allowed else { fail("macOS camera or microphone access is unavailable.") }
            let destination = URL(fileURLWithPath: request.path)
            let capture = Capture(workingDirectory: destination.deletingLastPathComponent())
            let captureRequest = MediaRequest(version: 1, operation: request.operation, code: "",
                camera: "back", seconds: request.seconds, microphone: request.microphone)
            capture.start(captureRequest, camera: needsCamera ? devices.cameras.first : nil,
                          microphone: needsMic ? devices.microphones.first : nil) { result in
                switch result {
                case .success(let media):
                    do {
                        switch media {
                        case .photo(let data):
                            try data.write(to: destination)
                        case .file(let url, _):
                            try FileManager.default.moveItem(at: url, to: destination)
                        }
                        exit(0)
                    } catch {
                        media.removeFile()
                        fail("Could not write the Continuity capture.")
                    }
                case .failure(let error):
                    fail("Continuity capture failed: \(error.rawValue).")
                }
            }
            DispatchQueue.global().async {
                while let line = readLine() {
                    if line == "stop" {
                        capture.stopRecording()
                        return
                    }
                }
                capture.cancel()
            }
        }
    }

    private static func authorize(_ requests: ArraySlice<AVMediaType>, completion: @escaping (Bool) -> Void) {
        guard let next = requests.first else {
            completion(true)
            return
        }
        switch AVCaptureDevice.authorizationStatus(for: next) {
        case .authorized:
            authorize(requests.dropFirst(), completion: completion)
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: next) { allowed in
                DispatchQueue.main.async {
                    if allowed {
                        authorize(requests.dropFirst(), completion: completion)
                    } else {
                        completion(false)
                    }
                }
            }
        default:
            completion(false)
        }
    }

    private static func fail(_ message: String) -> Never {
        FileHandle.standardError.write(Data((message + "\n").utf8))
        exit(1)
    }
}
