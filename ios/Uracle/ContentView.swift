import SwiftUI

struct ContentView: View {
    @State private var input = ""
    @State private var fraction = 0.0
    @State private var speed: Int64 = 0
    @State private var stage: UInt8 = 0
    @State private var busy = false
    @State private var message = "Paste a direct MP4 or VOD m3u8 URL you are allowed to save."
    @State private var files: [URL] = []

    private var stageText: String {
        ["Probing", "Downloading", "Merging", "Done"][Int(min(stage, 3))]
    }

    var body: some View {
        NavigationSplitView {
            List {
                Section("New download") {
                    TextField("https://.../video.mp4", text: $input)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        .disableAutocorrection(true)
                    ProgressView(value: fraction)
                    HStack {
                        Text(stageText)
                        Spacer()
                        Text(String(format: "%.1f MB/s", Double(speed) / 1_048_576))
                            .monospacedDigit().foregroundStyle(.secondary)
                    }
                    .font(.footnote)
                    Button(busy ? "Working..." : "Download") { Task { await start() } }
                        .buttonStyle(.borderedProminent)
                        .disabled(busy || input.trimmingCharacters(in: .whitespaces).isEmpty)
                    if busy { Button("Cancel", role: .destructive) { UracleBridge.shared.cancel() } }
                }
                Section("Status") { Text(message).font(.footnote).foregroundStyle(.secondary) }
            }
            .navigationTitle("Uracle")
        } detail: {
            List(files, id: \.self) { url in
                VStack(alignment: .leading) {
                    Text(url.lastPathComponent).lineLimit(1)
                    Text(byteSize(url)).font(.caption).foregroundStyle(.secondary)
                }
            }
            .overlay { if files.isEmpty { ContentUnavailableView("No files yet", systemImage: "tray") } }
            .navigationTitle("Downloads")
            .toolbar { Button("Refresh", systemImage: "arrow.clockwise") { refresh() } }
        }
        .onAppear(perform: refresh)
    }

    private func start() async {
        busy = true
        defer { busy = false; refresh() }
        fraction = 0
        do {
            let saved = try await UracleBridge.shared.download(url: input) { f, s, st in
                fraction = f
                speed = s
                stage = st
            }
            message = "Saved: \(saved.lastPathComponent)"
        } catch {
            message = "Failed: \(error.localizedDescription)"
        }
    }

    private func refresh() { files = UracleBridge.shared.documents }

    private func byteSize(_ url: URL) -> String {
        let n = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
        return String(format: "%.2f MB", Double(n ?? 0) / 1_048_576)
    }
}
