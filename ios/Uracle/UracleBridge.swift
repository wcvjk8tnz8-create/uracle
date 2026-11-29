import Foundation

private final class CallbackBox {
    let onProgress: (Double, Int64, UInt8) -> Void
    init(_ onProgress: @escaping (Double, Int64, UInt8) -> Void) {
        self.onProgress = onProgress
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

    /// Runs the blocking Rust call on a background queue and reports progress.
    func download(
        url: String,
        threads: UInt32 = 12,
        onProgress: @escaping (Double, Int64, UInt8) -> Void
    ) async throws -> URL {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let fallback = "uracle-\(Int(Date().timeIntervalSince1970)).ts"
        var name = URL(string: url)?.lastPathComponent ?? fallback
        if name.isEmpty { name = fallback }
        if name.lowercased().hasSuffix(".m3u8") {
            name = (name as NSString).deletingPathExtension + ".ts"
        }
        let dest = docs.appendingPathComponent(name)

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

                let result: String = url.withCString { u in
                    dest.path.withCString { d in
                        guard let raw = uracle_download(u, d, threads, 1, cb, ctx) else {
                            return "{\"ok\":false,\"error\":\"bridge returned null\"}"
                        }
                        defer { uracle_free_string(raw) }
                        return String(cString: raw)
                    }
                }
                Unmanaged<CallbackBox>.fromOpaque(ctx).release()

                guard let data = result.data(using: .utf8),
                      let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
                else {
                    continuation.resume(throwing: UracleError.failed(result))
                    return
                }
                if json["ok"] as? Bool == true {
                    continuation.resume(returning: dest)
                } else {
                    let msg = json["error"] as? String ?? "unknown error"
                    continuation.resume(throwing: UracleError.failed(msg))
                }
            }
        }
    }

    func cancel() { uracle_request_cancel() }

    var documents: [URL] {
        let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        return (try? FileManager.default.contentsOfDirectory(
            at: dir, includingPropertiesForKeys: [.fileSizeKey], options: .skipsHiddenFiles)) ?? []
    }
}
