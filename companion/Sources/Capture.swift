import AVFoundation
import Foundation

enum Operation: String, Codable {
    case status, photo, audio, video, stop
}

struct MediaRequest: Decodable {
    let version: Int
    let operation: Operation
    let code: String
    let camera: String?
    let seconds: Int?
    let microphone: Bool?

    var valid: Bool {
        guard version == 1 else { return false }
        let hasCamera = operation == .photo || operation == .video
        if let camera = camera, !hasCamera || (camera != "front" && camera != "back") { return false }
        if operation == .audio || operation == .video {
            guard let seconds = seconds, (1...120).contains(seconds) else { return false }
        } else if seconds != nil {
            return false
        }
        return operation == .video || microphone == nil
    }
}

enum CaptureError: String, Error {
    case permission, unavailable, capture_failed, inactive
}

enum CapturePayload {
    case photo(Data)
    case file(URL, mime: String)

    func removeFile() {
        if case let .file(url, _) = self {
            try? FileManager.default.removeItem(at: url)
        }
    }
}

final class Capture: NSObject, AVCapturePhotoCaptureDelegate, AVCaptureFileOutputRecordingDelegate, AVAudioRecorderDelegate {
    typealias Completion = (Result<CapturePayload, CaptureError>) -> Void

    private let queue = DispatchQueue(label: "dev.iphoneharness.capture")
    private let workingDirectory: URL
    private var finish: Completion?
    private var session: AVCaptureSession?
    private var photo: AVCapturePhotoOutput?
    private var fileRecorder: AVCaptureFileOutput?
    private var fileMIME: String?
    private var audio: AVAudioRecorder?
    private var deadline: DispatchWorkItem?
    private var fileURL: URL?
    private var usesAudioSession = false
    private var pendingFileStop = false

    init(workingDirectory: URL = FileManager.default.temporaryDirectory) {
        self.workingDirectory = workingDirectory
        super.init()
    }

    func start(_ request: MediaRequest, camera: AVCaptureDevice? = nil,
               microphone: AVCaptureDevice? = nil, completion: @escaping Completion) {
        queue.async {
            guard self.finish == nil else {
                completion(.failure(.unavailable))
                return
            }
            self.finish = completion
            do {
                switch request.operation {
                case .photo, .video:
                    try self.startCamera(request, cameraSource: camera, microphoneSource: microphone)
                case .audio:
                    #if os(macOS)
                    if let microphone = microphone {
                        try self.startExternalAudio(device: microphone, seconds: request.seconds ?? 10)
                    } else {
                        try self.startAudio(seconds: request.seconds ?? 10)
                    }
                    #else
                    try self.startAudio(seconds: request.seconds ?? 10)
                    #endif
                case .status, .stop:
                    throw CaptureError.unavailable
                }
            } catch let error as CaptureError {
                self.complete(.failure(error))
            } catch {
                self.complete(.failure(.capture_failed))
            }
        }
    }

    func stopRecording() {
        queue.async { self.finishRecording() }
    }

    func cancel() {
        queue.async {
            guard self.finish != nil else { return }
            if let output = self.fileRecorder, output.isRecording {
                output.stopRecording()
            }
            self.audio?.stop()
            self.complete(.failure(.inactive))
        }
    }

    private func startCamera(_ request: MediaRequest, cameraSource: AVCaptureDevice?,
                             microphoneSource: AVCaptureDevice?) throws {
        guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else {
            throw CaptureError.permission
        }
        let position: AVCaptureDevice.Position = request.camera == "front" ? .front : .back
        guard let camera = cameraSource ?? AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: position) else {
            throw CaptureError.unavailable
        }

        let session = AVCaptureSession()
        let videoInput = try AVCaptureDeviceInput(device: camera)
        guard session.canAddInput(videoInput) else { throw CaptureError.unavailable }
        session.addInput(videoInput)
        self.session = session

        if request.operation == .photo {
            let output = AVCapturePhotoOutput()
            guard session.canAddOutput(output) else { throw CaptureError.unavailable }
            if session.canSetSessionPreset(.photo) { session.sessionPreset = .photo }
            session.addOutput(output)
            orient(output, camera: camera)
            photo = output
            session.startRunning()
            guard session.isRunning else { throw CaptureError.capture_failed }
            let settings = AVCapturePhotoSettings(format: [AVVideoCodecKey: AVVideoCodecType.jpeg])
            output.capturePhoto(with: settings, delegate: self)
            return
        }

        if request.microphone == true {
            guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
                throw CaptureError.permission
            }
            guard let microphone = microphoneSource ?? AVCaptureDevice.default(for: .audio) else {
                throw CaptureError.unavailable
            }
            let audioInput = try AVCaptureDeviceInput(device: microphone)
            guard session.canAddInput(audioInput) else { throw CaptureError.unavailable }
            session.addInput(audioInput)
        }

        let output = AVCaptureMovieFileOutput()
        guard session.canAddOutput(output) else { throw CaptureError.unavailable }
        if session.canSetSessionPreset(.hd1280x720) { session.sessionPreset = .hd1280x720 }
        session.addOutput(output)
        orient(output, camera: camera)
        output.maxRecordedFileSize = 200 * 1024 * 1024
        output.minFreeDiskSpaceLimit = 64 * 1024 * 1024
        let seconds = request.seconds ?? 10
        output.maxRecordedDuration = CMTime(value: Int64(seconds), timescale: 1)
        fileRecorder = output
        fileMIME = "video/quicktime"

        let url = temporary("mov")
        fileURL = url
        session.startRunning()
        guard session.isRunning else { throw CaptureError.capture_failed }
        output.startRecording(to: url, recordingDelegate: self)
        stop(after: seconds)
    }

    #if os(macOS)
    private func startExternalAudio(device: AVCaptureDevice, seconds: Int) throws {
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
            throw CaptureError.permission
        }
        let session = AVCaptureSession()
        let input = try AVCaptureDeviceInput(device: device)
        let output = AVCaptureAudioFileOutput()
        guard session.canAddInput(input), session.canAddOutput(output),
              AVCaptureAudioFileOutput.availableOutputFileTypes().contains(.m4a) else {
            throw CaptureError.unavailable
        }
        session.addInput(input)
        session.addOutput(output)
        output.maxRecordedDuration = CMTime(value: Int64(seconds), timescale: 1)
        output.audioSettings = [AVFormatIDKey: kAudioFormatMPEG4AAC]
        fileRecorder = output
        fileMIME = "audio/mp4"
        self.session = session

        let url = temporary("m4a")
        fileURL = url
        session.startRunning()
        guard session.isRunning else { throw CaptureError.capture_failed }
        output.startRecording(to: url, outputFileType: .m4a, recordingDelegate: self)
        stop(after: seconds)
    }
    #endif

    private func startAudio(seconds: Int) throws {
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
            throw CaptureError.permission
        }
        #if os(iOS)
        let audioSession = AVAudioSession.sharedInstance()
        try audioSession.setCategory(.record, mode: .default)
        try audioSession.setActive(true)
        usesAudioSession = true
        #endif

        let url = temporary("m4a")
        fileURL = url
        let recorder = try AVAudioRecorder(url: url, settings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: 44_100,
            AVNumberOfChannelsKey: 1,
            AVEncoderBitRateKey: 96_000
        ])
        recorder.delegate = self
        audio = recorder
        guard recorder.record(forDuration: Double(seconds)) else { throw CaptureError.capture_failed }
        stop(after: seconds)
    }

    private func stop(after seconds: Int) {
        let item = DispatchWorkItem { [weak self] in self?.finishRecording() }
        deadline = item
        queue.asyncAfter(deadline: .now() + .seconds(seconds), execute: item)
    }

    private func finishRecording() {
        if let output = fileRecorder {
            if output.isRecording { output.stopRecording() }
            else { pendingFileStop = true }
        } else if let audio = audio, let url = fileURL {
            audio.stop()
            complete(.success(.file(url, mime: "audio/mp4")))
        }
    }

    private func complete(_ result: Result<CapturePayload, CaptureError>) {
        guard let callback = finish else { return }
        finish = nil
        deadline?.cancel()
        deadline = nil
        pendingFileStop = false
        photo = nil
        fileRecorder = nil
        fileMIME = nil
        audio = nil
        session?.stopRunning()
        session = nil
        #if os(iOS)
        if usesAudioSession {
            try? AVAudioSession.sharedInstance().setActive(false)
        }
        #endif
        usesAudioSession = false
        if case .failure = result, let url = fileURL {
            try? FileManager.default.removeItem(at: url)
        }
        fileURL = nil
        callback(result)
    }

    private func temporary(_ suffix: String) -> URL {
        workingDirectory
            .appendingPathComponent(UUID().uuidString)
            .appendingPathExtension(suffix)
    }

    private func orient(_ output: AVCaptureOutput, camera: AVCaptureDevice) {
        let rotation = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: nil)
        let angle = rotation.videoRotationAngleForHorizonLevelCapture
        if let connection = output.connection(with: .video), connection.isVideoRotationAngleSupported(angle) {
            connection.videoRotationAngle = angle
        }
    }

    func photoOutput(_ output: AVCapturePhotoOutput, didFinishProcessingPhoto captured: AVCapturePhoto, error: Error?) {
        let data = error == nil ? captured.fileDataRepresentation() : nil
        queue.async {
            guard self.photo === output else { return }
            if let data = data {
                self.complete(.success(.photo(data)))
            } else {
                self.complete(.failure(.capture_failed))
            }
        }
    }

    func fileOutput(_ output: AVCaptureFileOutput, didStartRecordingTo url: URL,
                    from connections: [AVCaptureConnection]) {
        queue.async {
            guard self.fileRecorder === output, self.pendingFileStop else { return }
            output.stopRecording()
        }
    }

    func fileOutput(_ output: AVCaptureFileOutput, didFinishRecordingTo url: URL,
                    from connections: [AVCaptureConnection], error: Error?) {
        let playable = error == nil || ((error as NSError?)?.userInfo[AVErrorRecordingSuccessfullyFinishedKey] as? Bool) == true
        queue.async {
            guard self.fileRecorder === output, let mime = self.fileMIME else {
                try? FileManager.default.removeItem(at: url)
                return
            }
            if playable {
                self.complete(.success(.file(url, mime: mime)))
            } else {
                self.complete(.failure(.capture_failed))
            }
        }
    }

    func audioRecorderDidFinishRecording(_ recorder: AVAudioRecorder, successfully success: Bool) {
        queue.async {
            guard self.audio === recorder, let url = self.fileURL else { return }
            if success {
                self.complete(.success(.file(url, mime: "audio/mp4")))
            } else {
                self.complete(.failure(.capture_failed))
            }
        }
    }
}
