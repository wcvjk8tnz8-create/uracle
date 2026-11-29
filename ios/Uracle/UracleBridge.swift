import Foundation

private final class CallbackBox {
    let onProgress: (Double, Int64, UInt8) -> Void
    init(_ onProgress: @escaping (Double, Int64, UInt8) -> Void) {
        self.onProgress = onProgress
    }
}

struct ProbeInfo {
    var suggestedName: String
    var isHLS: Bool
    var format: String
    var ext: String
}

struct DownloadResult {
    var url: URL
    var format: String
    var ext: String
    var applePlayable: Bool
}

struct SavedFile: Identifiable, Hashable {
    let id = UUID()
    let url: URL
    var name: String { url.lastPathComponent }
    var ext: String { url.pathExtension.lowercased() }
    var format: String {
        switch ext {
        case "mp4": return "MP4"
        case "mov": return "MOV"
        case "m4v": return "M4V"
        case "ts": return "MPEG-TS"
        case "webm": return "WebM"
        case "mkv": return "MKV"
        case "mp3": return "MP3"
        case "m4a": return "M4A"
        default: return ext.isEmpty ? "Unknown" : ext.uppercased()
        }
    }
    var applePlayable: Bool { ["mp4", "mov", "m4v", "mp3", "m4a", "aac"].contains(ext) }
    var size: Int64 {
        Int64((try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize).flatMap { $0 } ?? 0)
    }
}

enum UracleError: LocalizedError {
    case invalidUTF8
    case failed(String)

    var errorDescription: String? {
        switch self {
        case .invalidUTF8: return "Invalid URL or path"
        case .failed(let m): return m
        }
    }
}

final class UracleBridge {
    static let shared = UracleBridge()

    private func withCString<T>(_ s: String, _ body: (UnsafePointer<CChar>) -> T) -> T {
        s.withCString(body)
    }

    private func callJSON(_ raw: UnsafeMutablePointer<CChar>?) -> [String: Any] {
        guard let raw else { return ["ok": false, "error": "bridge returned null"] }
        defer { uracle_free_string(raw) }
        let s = String(cString: raw)
        guard let d = s.data(using: .utf8),
              let j = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else {
            return ["ok": false, "error": s]
        }
        return j
    }

    /// Prefill the "new task" sheet without downloading anything.
    func inspect(url: String) async -> ProbeInfo? {
        await withCheckedContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async {
                let j = url.withCString { self.callJSON(uracle_inspect($0)) }
                guard j["ok"] as? Bool == true else { cont.resume(returning: nil); return }
                cont.resume(returning: ProbeInfo(
                    suggestedName: j["suggested_name"] as? String ?? "video.mp4",
                    isHLS: j["hls"] as? Bool ?? false,
                    format: j["format"] as? String ?? "MP4",
                    ext: j["ext"] as? String ?? "mp4"
                ))
            }
        }
    }

    /// Blocking Rust call on a background queue; returns the REAL saved path.
    func download(
        url: String,
        filename: String,
        threads: UInt32 = 12,
        onProgress: @escaping (Double, Int64, UInt8) -> Void
    ) async throws -> DownloadResult {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let safe = filename.isEmpty ? "video.mp4" : filename
        let dest = docs.appendingPathComponent(safe)

        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let box = CallbackBox(onProgress)
                let ctx = Unmanaged.passRetained(box).toOpaque()

                let cb: @convention(c) (UracleProgressC, UnsafeMutableRawPointer?) -> Void = { p, userdata in
                    guard let userdata else { return }
                    let b = Unmanaged<CallbackBox>.fromOpaque(userdata).takeUnretainedValue()
                    let fraction = p.total > 0 ? Double(p.downloaded) / Double(p.total) : 0
                    DispatchQueue.main.async {
                        b.onProgress(min(fraction, 1.0), Int64(p.speed_bps), p.stage)
                    }
                }

                let json: [String: Any] = url.withCString { u in
                    dest.path.withCString { d in
                        self.callJSON(uracle_download(u, d, threads, 1, cb, ctx))
                    }
                }
                Unmanaged<CallbackBox>.fromOpaque(ctx).release()

                if json["ok"] as? Bool == true {
                    let realPath = json["path"] as? String ?? dest.path
                    continuation.resume(returning: DownloadResult(
                        url: URL(fileURLWithPath: realPath),
                        format: json["format"] as? String ?? "MP4",
                        ext: json["ext"] as? String ?? "mp4",
                        applePlayable: json["apple_playable"] as? Bool ?? true
                    ))
                } else {
                    continuation.resume(throwing: UracleError.failed(json["error"] as? String ?? "unknown error"))
                }
            }
        }
    }

    func cancel() { uracle_request_cancel() }

    var documents: [SavedFile] {
        let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let urls = (try? FileManager.default.contentsOfDirectory(
            at: dir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey],
            options: .skipsHiddenFiles)) ?? []
        return urls.map(SavedFile.init).sorted { $0.url.lastPathComponent < $1.url.lastPathComponent }
    }

    func delete(_ file: SavedFile) throws {
        try FileManager.default.removeItem(at: file.url)
    }
}
