import AVFoundation
import SwiftUI
#if os(iOS)
import UIKit
#endif

@main
struct HarnessMediaApp: App {
    @StateObject private var server = MediaServer()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            VStack(alignment: .leading, spacing: 20) {
                Text("iPhone Harness Media").font(.title2.bold())
                if let activity = server.activity {
                    Label(activity, systemImage: "record.circle")
                        .font(.headline)
                        .foregroundStyle(.red)
                    if server.recording {
                        Button("Stop recording") { server.stopRecording() }
                    }
                }
                if !server.cameraAllowed {
                    Button("Allow Camera") { server.authorize(.video) }
                }
                if !server.microphoneAllowed {
                    Button("Allow Microphone") { server.authorize(.audio) }
                }
                if let code = server.code {
                    Text("USB session code").foregroundStyle(.secondary)
                    Text(code).font(.title.monospacedDigit())
                    Text("USB control is active for up to 10 minutes while this app is open.")
                        .foregroundStyle(.secondary)
                    Button("Disable USB control") { server.disable() }
                } else {
                    Button("Enable USB control") { server.enable() }
                        .buttonStyle(.borderedProminent)
                }
                if server.failed {
                    Text("Could not start the local USB listener.").foregroundStyle(.red)
                }
            }
            .padding(24)
            .onAppear { server.updatePermissions() }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active {
                    server.updatePermissions()
                } else {
                    server.disable()
                }
            }
            .onChange(of: server.activity) { _, activity in
                #if os(iOS)
                UIApplication.shared.isIdleTimerDisabled = activity != nil
                #endif
            }
        }
    }
}
