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
    private var finish: Completion?
    private var session: AVCaptureSession?
    private var photo: AVCapturePhotoOutput?
    private var movie: AVCaptureMovieFileOutput?
    private var audio: AVAudioRecorder?
    private var deadline: DispatchWorkItem?
    private var fileURL: URL?
    private var usesAudioSession = false
    private var pendingMovieStop = false

    func start(_ request: MediaRequest, completion: @escaping Completion) {
        queue.async {
            guard self.finish == nil else {
                completion(.failure(.unavailable))
                return
            }
            self.finish = completion
            do {
                switch request.operation {
                case .photo, .video:
                    try self.startCamera(request)
                case .audio:
                    try self.startAudio(seconds: request.seconds ?? 10)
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
            if let movie = self.movie, movie.isRecording {
                movie.stopRecording()
            }
            self.audio?.stop()
            self.complete(.failure(.inactive))
        }
    }

    private func startCamera(_ request: MediaRequest) throws {
        guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else {
            throw CaptureError.permission
        }
        let position: AVCaptureDevice.Position = request.camera == "front" ? .front : .back
        guard let camera = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: position) else {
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
            guard let microphone = AVCaptureDevice.default(for: .audio) else {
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
        movie = output

        let url = temporary("mov")
        fileURL = url
        session.startRunning()
        guard session.isRunning else { throw CaptureError.capture_failed }
        output.startRecording(to: url, recordingDelegate: self)
        stop(after: seconds)
    }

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
        if let movie = movie {
            if movie.isRecording { movie.stopRecording() }
            else { pendingMovieStop = true }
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
        pendingMovieStop = false
        photo = nil
        movie = nil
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
        FileManager.default.temporaryDirectory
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
            guard self.movie === output, self.pendingMovieStop else { return }
            self.movie?.stopRecording()
        }
    }

    func fileOutput(_ output: AVCaptureFileOutput, didFinishRecordingTo url: URL,
                    from connections: [AVCaptureConnection], error: Error?) {
        let playable = error == nil || ((error as NSError?)?.userInfo[AVErrorRecordingSuccessfullyFinishedKey] as? Bool) == true
        queue.async {
            guard self.movie === output else {
                try? FileManager.default.removeItem(at: url)
                return
            }
            if playable {
                self.complete(.success(.file(url, mime: "video/quicktime")))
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
