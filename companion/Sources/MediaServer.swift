import AVFoundation
import Combine
import Foundation
import Network

private struct Reply: Encodable {
    let ok: Bool
    let bytes: UInt64
    var mime: String? = nil
    var error: String? = nil
    var camera_allowed: Bool? = nil
    var microphone_allowed: Bool? = nil
    var recording: Bool? = nil
}

private final class Client {
    let connection: NWConnection
    var deadline: DispatchWorkItem?
    var file: FileHandle?
    var url: URL?

    init(_ connection: NWConnection) {
        self.connection = connection
    }
}

final class MediaServer: ObservableObject {
    @Published private(set) var code: String?
    @Published private(set) var cameraAllowed = false
    @Published private(set) var microphoneAllowed = false
    @Published private(set) var activity: String?
    @Published private(set) var recording = false
    @Published private(set) var failed = false

    private static let port: NWEndpoint.Port = 43125
    private static let maxCapture: UInt64 = 256 * 1024 * 1024
    private let capture = Capture()
    private var listener: NWListener?
    private var expiry: DispatchWorkItem?
    private var clients: [UUID: Client] = [:]
    private var owner: UUID?
    private var remainingAttempts = 5

    func updatePermissions() {
        cameraAllowed = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
        microphoneAllowed = AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
    }

    func authorize(_ media: AVMediaType) {
        AVCaptureDevice.requestAccess(for: media) { [weak self] _ in
            DispatchQueue.main.async { self?.updatePermissions() }
        }
    }

    func enable() {
        guard listener == nil else { return }
        updatePermissions()
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: Self.port)
        parameters.acceptLocalOnly = true
        do {
            let candidate = try NWListener(using: parameters)
            listener = candidate
            remainingAttempts = 5
            failed = false
            candidate.newConnectionHandler = { [weak self] in self?.accept($0) }
            candidate.stateUpdateHandler = { [weak self, weak candidate] state in
                guard let self = self, let candidate = candidate, self.listener === candidate else { return }
                switch state {
                case .ready:
                    self.code = String(format: "%08d", Int.random(in: 0...99_999_999))
                    let expiry = DispatchWorkItem { [weak self] in self?.disable() }
                    self.expiry = expiry
                    DispatchQueue.main.asyncAfter(deadline: .now() + .seconds(600), execute: expiry)
                case .failed:
                    self.disable()
                    self.failed = true
                default:
                    break
                }
            }
            candidate.start(queue: .main)
        } catch {
            failed = true
            disable()
        }
    }

    func disable() {
        code = nil
        expiry?.cancel()
        expiry = nil
        listener?.cancel()
        listener = nil
        for id in Array(clients.keys) { close(id) }
    }

    func stopRecording() {
        capture.stopRecording()
    }

    private func accept(_ connection: NWConnection) {
        guard code != nil, clients.count < 4,
              case .hostPort(let host, _) = connection.endpoint,
              host == NWEndpoint.Host("127.0.0.1") || host == NWEndpoint.Host("::1") else {
            connection.cancel()
            return
        }
        let id = UUID()
        let client = Client(connection)
        clients[id] = client
        connection.stateUpdateHandler = { [weak self] state in
            switch state {
            case .failed, .cancelled: self?.close(id)
            default: break
            }
        }
        connection.start(queue: .main)
        let limit = DispatchWorkItem { [weak self] in self?.close(id) }
        client.deadline = limit
        DispatchQueue.main.asyncAfter(deadline: .now() + .seconds(8), execute: limit)
        receive(id, previous: Data())
    }

    private func receive(_ id: UUID, previous: Data) {
        guard let client = clients[id] else { return }
        client.connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { [weak self] data, _, done, error in
            guard let self = self, self.clients[id] != nil else { return }
            guard error == nil, let data = data, previous.count + data.count <= 4096 else {
                self.close(id)
                return
            }
            var header = previous
            header.append(data)
            if let newline = header.firstIndex(of: 10) {
                let decoded = try? JSONDecoder().decode(MediaRequest.self, from: header.prefix(upTo: newline))
                guard let request = decoded, request.valid, newline == header.count - 1 else {
                    self.send(id, reply: Reply(ok: false, bytes: 0, error: "invalid"))
                    return
                }
                self.handle(request, id: id)
            } else if done {
                self.close(id)
            } else {
                self.receive(id, previous: header)
            }
        }
    }

    private func handle(_ request: MediaRequest, id: UUID) {
        clients[id]?.deadline?.cancel()
        guard let code = code else {
            send(id, reply: Reply(ok: false, bytes: 0, error: "inactive"))
            return
        }
        guard request.code == code else {
            remainingAttempts -= 1
            if remainingAttempts == 0 { disable() }
            else { send(id, reply: Reply(ok: false, bytes: 0, error: "code")) }
            return
        }

        switch request.operation {
        case .status:
            updatePermissions()
            send(id, reply: Reply(ok: true, bytes: 0, camera_allowed: cameraAllowed,
                                  microphone_allowed: microphoneAllowed, recording: recording))
        case .stop:
            guard recording else {
                send(id, reply: Reply(ok: false, bytes: 0, error: "no_capture"))
                return
            }
            stopRecording()
            send(id, reply: Reply(ok: true, bytes: 0))
        case .photo, .audio, .video:
            guard owner == nil else {
                send(id, reply: Reply(ok: false, bytes: 0, error: "busy"))
                return
            }
            owner = id
            recording = request.operation != .photo
            activity = recording ? (request.operation == .audio ? "Recording microphone" : "Recording video") : "Taking photo"
            clients[id]?.connection.receive(minimumIncompleteLength: 1, maximumLength: 1) { [weak self] _, _, _, _ in
                self?.close(id)
            }
            capture.start(request) { [weak self] result in
                DispatchQueue.main.async { self?.completed(id, result: result) }
            }
        }
    }

    private func completed(_ id: UUID, result: Result<CapturePayload, CaptureError>) {
        guard owner == id, let client = clients[id] else {
            try? result.get().removeFile()
            return
        }
        owner = nil
        activity = nil
        recording = false

        switch result {
        case .failure(let error):
            send(id, reply: Reply(ok: false, bytes: 0, error: error.rawValue))
        case .success(.photo(let data)):
            guard !data.isEmpty, data.count <= Int(Self.maxCapture) else {
                send(id, reply: Reply(ok: false, bytes: 0, error: "capture_failed"))
                return
            }
            send(id, reply: Reply(ok: true, bytes: UInt64(data.count), mime: "image/jpeg"), payload: data)
        case .success(.file(let url, let mime)):
            client.url = url
            guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
                  let length = (attributes[.size] as? NSNumber)?.uint64Value, length > 0,
                  length <= Self.maxCapture, let file = try? FileHandle(forReadingFrom: url) else {
                send(id, reply: Reply(ok: false, bytes: 0, error: "capture_failed"))
                return
            }
            client.file = file
            send(id, reply: Reply(ok: true, bytes: length, mime: mime), fileBytes: length)
        }
    }

    private func send(_ id: UUID, reply: Reply, payload: Data = Data(), fileBytes: UInt64 = 0) {
        guard let client = clients[id], var header = try? JSONEncoder().encode(reply) else {
            close(id)
            return
        }
        header.append(10)
        header.append(payload)
        client.connection.send(content: header, completion: .contentProcessed { [weak self] error in
            guard let self = self else { return }
            if error == nil && fileBytes > 0 {
                self.sendFile(id, remaining: fileBytes)
            } else {
                self.close(id)
            }
        })
    }

    private func sendFile(_ id: UUID, remaining: UInt64) {
        guard let client = clients[id], remaining > 0,
              let data = try? client.file?.read(upToCount: Int(min(256_000, remaining))), !data.isEmpty else {
            close(id)
            return
        }
        client.connection.send(content: data, completion: .contentProcessed { [weak self] error in
            if error != nil { self?.close(id) }
            else { self?.sendFile(id, remaining: remaining - UInt64(data.count)) }
        })
    }

    private func close(_ id: UUID) {
        guard let client = clients.removeValue(forKey: id) else { return }
        client.deadline?.cancel()
        client.connection.cancel()
        try? client.file?.close()
        if let url = client.url { try? FileManager.default.removeItem(at: url) }
        if owner == id {
            owner = nil
            activity = nil
            recording = false
            capture.cancel()
        }
    }
}
