import SwiftUI

struct DownloadTask: Identifiable {
    let id = UUID()
    let url: String
    let name: String
    var format: String
    var state: String
    var fraction: Double
    var speed: Int64
}

struct ContentView: View {
    @State private var showNewTask = false
    @State private var link = ""
    @State private var filename = ""
    @State private var threads: Double = 12
    @State private var probeNote = "貼上連結後會自動帶出檔名與格式"
    @State private var inspecting = false

    @State private var tasks: [DownloadTask] = []
    @State private var activeID: UUID?
    @State private var busy = false
    @State private var message = "貼上你有權儲存的直鏈影片或 VOD m3u8。"
    @State private var files: [SavedFile] = []
    @State private var playerFile: SavedFile?
    @State private var shareFile: SavedFile?
    @State private var fileToDelete: SavedFile?

    private func stageText(_ s: Int) -> String {
        ["探測", "下載中", "合併中", "完成"][min(max(s, 0), 3)]
    }

    private var deleteBinding: Binding<Bool> {
        Binding(get: { fileToDelete != nil }, set: { if !$0 { fileToDelete = nil } })
    }

    var body: some View {
        NavigationSplitView {
            List {
                Section {
                    Button {
                        showNewTask = true
                    } label: {
                        Label("新建下載任務", systemImage: "plus.circle.fill")
                    }
                    .buttonStyle(.borderedProminent)
                }

                Section("目前任務") {
                    if tasks.isEmpty {
                        Text("尚無任務").foregroundStyle(.secondary).font(.footnote)
                    }
                    ForEach(tasks) { t in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(t.name).lineLimit(1).font(.subheadline)
                                Spacer()
                                Text(t.format).font(.caption2)
                                    .padding(.horizontal, 6).padding(.vertical, 2)
                                    .background(.thinMaterial, in: Capsule())
                            }
                            ProgressView(value: t.fraction)
                            HStack {
                                Text(t.state)
                                Spacer()
                                Text(String(format: "%.1f MB/s", Double(t.speed) / 1_048_576))
                                    .monospacedDigit()
                            }
                            .font(.caption).foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 4)
                        .swipeActions {
                            if t.id == activeID {
                                Button("取消", role: .destructive) { UracleBridge.shared.cancel() }
                            }
                        }
                    }
                }

                Section("狀態") {
                    Text(message).font(.footnote).foregroundStyle(.secondary)
                }
            }
            .navigationTitle("Uracle")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("清除紀錄", systemImage: "trash") { tasks.removeAll() }
                }
            }
        } detail: {
            List {
                ForEach(files) { f in
                    HStack(spacing: 12) {
                        Image(systemName: f.applePlayable ? "play.rectangle.fill" : "doc.questionmark")
                            .font(.title2)
                            .foregroundStyle(f.applePlayable ? .accent : .orange)
                            .frame(width: 34)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(f.name).lineLimit(1).font(.subheadline)
                            HStack(spacing: 8) {
                                Text(f.format).font(.caption2).bold()
                                Text(String(format: "%.2f MB", Double(f.size) / 1_048_576))
                                    .font(.caption2).foregroundStyle(.secondary)
                                if !f.applePlayable {
                                    Text("iOS 原生不支援 TS·用其他 App 開啟")
                                        .font(.caption2).foregroundStyle(.orange)
                                }
                            }
                        }
                        Spacer()
                        Button { open(f) } label: {
                            Image(systemName: f.applePlayable ? "play.circle" : "square.and.arrow.up")
                                .font(.title3)
                        }
                        .buttonStyle(.borderless)
                    }
                    .padding(.vertical, 4)
                    .swipeActions(edge: .trailing) {
                        Button("刪除", role: .destructive) { fileToDelete = f }
                        Button("分享") { shareFile = f }
                    }
                }
            }
            .overlay { if files.isEmpty { ContentUnavailableView("還沒有檔案", systemImage: "tray") } }
            .navigationTitle("檔案庫")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("重新整理", systemImage: "arrow.clockwise") { refresh() }
                }
            }
        }
        .onAppear(perform: refresh)
        .sheet(isPresented: $showNewTask) { newTaskSheet }
        .sheet(item: $playerFile) { PlayerView(file: $0) }
        .sheet(item: $shareFile) { OpenWithSheet(url: $0.url) }
        .alert("刪除檔案？", isPresented: deleteBinding) {
            Button("取消", role: .cancel) { fileToDelete = nil }
            Button("刪除", role: .destructive) {
                if let f = fileToDelete { try? UracleBridge.shared.delete(f); refresh() }
                fileToDelete = nil
            }
        } message: {
            Text(fileToDelete?.name ?? "")
        }
    }

    private var newTaskSheet: some View {
        NavigationStack {
            Form {
                Section("連結") {
                    TextField("https://example.com/video", text: $link)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        .disableAutocorrection(true)
                        .onChange(of: link) { _, v in Task { await probe(v) } }
                    if inspecting { ProgressView().scaleEffect(0.8) }
                    Text(probeNote).font(.caption).foregroundStyle(.secondary)
                }
                Section("任務設定") {
                    TextField("檔名", text: $filename)
                        .textInputAutocapitalization(.never)
                        .disableAutocorrection(true)
                    Stepper("並行連線：\(Int(threads))", value: $threads, in: 1...32)
                }
                Section {
                    Button {
                        showNewTask = false
                        Task { await start() }
                    } label: {
                        Label("開始下載", systemImage: "arrow.down.circle.fill")
                    }
                    .disabled(busy || link.trimmingCharacters(in: .whitespaces).isEmpty || filename.isEmpty)
                } footer: {
                    Text("只處理你有權儲存的直鏈 / 未加密 VOD 串流；DRM、加密流與直播會被拒絕。")
                }
            }
            .navigationTitle("新建任務")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button("取消") { showNewTask = false } }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func probe(_ v: String) async {
        guard let u = URL(string: v), u.scheme?.hasPrefix("http") == true else { return }
        inspecting = true
        defer { inspecting = false }
        guard let info = await UracleBridge.shared.inspect(url: v) else {
            probeNote = "無法探測，仍可手動輸入檔名"
            if filename.isEmpty { filename = "video.mp4" }
            return
        }
        filename = info.suggestedName
        probeNote = info.isHLS
            ? "HLS 串流 · 自動合併分片（fMP4 → MP4 / TS → MPEG-TS）"
            : "識別為 \(info.format) · 檔名可修改"
    }

    private func start() async {
        guard !busy else { return }
        busy = true
        defer { busy = false }
        let name = filename.isEmpty ? "video.mp4" : filename
        var task = DownloadTask(url: link, name: name, format: "…", state: "準備中", fraction: 0, speed: 0)
        let id = task.id
        activeID = id
        tasks.append(task)

        do {
            let r = try await UracleBridge.shared.download(url: link, filename: name,
                                                           threads: UInt32(threads)) { f, s, st in
                update(id: id) { t in
                    t.fraction = f
                    t.speed = s
                    t.state = stageText(Int(st))
                }
            }
            update(id: id) { t in
                t.fraction = 1
                t.format = r.format
                t.state = "完成 · \(r.url.lastPathComponent)"
                t.speed = 0
            }
            message = "已儲存：\(r.url.lastPathComponent)  [\(r.format)]"
        } catch {
            update(id: id) { t in t.state = "失敗：\(error.localizedDescription)" }
            message = "失敗：\(error.localizedDescription)"
        }
        activeID = nil
        refresh()
    }

    private func update(id: UUID, _ f: (inout DownloadTask) -> Void) {
        guard let i = tasks.firstIndex(where: { $0.id == id }) else { return }
        f(&tasks[i])
    }

    private func open(_ f: SavedFile) {
        if f.applePlayable { playerFile = f } else { shareFile = f }
    }

    private func refresh() { files = UracleBridge.shared.documents }
}
