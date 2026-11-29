import AVKit
import SwiftUI
import UIKit

/// Built-in preview. AVPlayer handles MP4/MOV/M4V/M4A natively.
struct PlayerView: View {
    let file: SavedFile
    @Environment(\.dismiss) private var dismiss
    @State private var player: AVPlayer?
    @State private var showShare = false

    var body: some View {
        NavigationStack {
            Group {
                if let player {
                    VideoPlayer(player: player)
                } else {
                    ContentUnavailableView("Cannot open", systemImage: "play.slash")
                }
            }
            .navigationTitle(file.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("完成") { dismiss() }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button { showShare = true } label: {
                        Image(systemName: "square.and.arrow.up")
                    }
                }
            }
            .sheet(isPresented: $showShare) { OpenWithSheet(url: file.url) }
            .onAppear {
                let p = AVPlayer(url: file.url)
                player = p
                p.play()
            }
            .onDisappear { player?.pause() }
        }
    }
}

/// MPEG-TS is not supported by AVFoundation; hand it to VLC / another player.
struct OpenWithSheet: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }

    func updateUIViewController(_ vc: UIActivityViewController, context: Context) {}
}
