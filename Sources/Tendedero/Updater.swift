import AppKit
import Combine
import Foundation

/// 更新出错时往 UI 带的消息。
struct UpdateError: LocalizedError {
    let message: String
    init(_ m: String) { message = m }
    var errorDescription: String? { message }
}

/// 检查更新 / 按下载通道下载 / 挂载 dmg 安装并重启。
/// 对应 Windows 版 main.rs 的 check_update / download_update / install_update。
/// 调用时机：设置窗口点「检查更新」「下载并安装」。
@MainActor
final class Updater: ObservableObject {
    struct UpdateInfo: Equatable {
        var current: String
        var latest: String
        var tag: String
        var hasUpdate: Bool
        var page: String
        var asset: String
        var url: String
        var size: Int64
        var notes: String
    }

    @Published var checking = false
    @Published var downloading = false
    @Published var status = ""
    @Published var info: UpdateInfo?
    @Published var progress: Double?
    @Published var channelName = ""

    /// 更新源 API。默认 GitHub；开发/验收时可用环境变量指到本地假数据（如 file:///…json）。
    private static var apiURL: String {
        if let override = ProcessInfo.processInfo.environment["LIANGYIJIA_UPDATE_API"], !override.isEmpty {
            return override
        }
        return "https://api.github.com/repos/\(UpdateSettings.repo)/releases/latest"
    }

    /// 速度文字：MB/s / KB/s / B/s。
    static func speedText(_ bps: Double) -> String {
        if bps >= 1048576 { return String(format: "%.2f MB/s", bps / 1048576) }
        if bps >= 1024 { return String(format: "%.0f KB/s", bps / 1024) }
        return String(format: "%.0f B/s", bps)
    }

    static func currentVersion() -> String {
        (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String) ?? "0"
    }

    /// a 比 b 新返回 true。按数字段比（1.10 > 1.9），v 前缀忽略。
    static func versionNewer(_ a: String, _ b: String) -> Bool {
        func nums(_ s: String) -> [Int] {
            var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
            while t.hasPrefix("v") || t.hasPrefix("V") { t.removeFirst() }
            return t.split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
        }
        let pa = nums(a), pb = nums(b)
        for i in 0..<max(pa.count, pb.count) {
            let x = i < pa.count ? pa[i] : 0
            let y = i < pb.count ? pb[i] : 0
            if x != y { return x > y }
        }
        return false
    }

    // MARK: 检查更新

    /// 问 GitHub API 要最新 release，挑出 macOS 的 dmg（优先 universal）。
    func check() {
        guard !checking, !downloading else { return }
        checking = true
        status = L("Checking…")
        Task { [weak self] in
            guard let self else { return }
            do {
                let result = try await Self.fetchLatest()
                self.info = result
                if result.hasUpdate {
                    self.status = String(format: L("New version %@ (current %@)"), result.tag, result.current)
                    // 验收/调试用：LIANGYIJIA_AUTO_INSTALL=1 时发现新版本就自动下载并安装
                    if ProcessInfo.processInfo.environment["LIANGYIJIA_AUTO_INSTALL"] == "1" {
                        self.downloadAndInstall()
                    }
                } else {
                    self.status = String(format: L("Already up to date (%@)."), result.latest)
                }
            } catch {
                self.status = String(format: L("Check failed: %@"), error.localizedDescription)
            }
            self.checking = false
        }
    }

    private static func fetchLatest() async throws -> UpdateInfo {
        guard let url = URL(string: apiURL) else { throw UpdateError(L("bad URL")) }
        var req = URLRequest(url: url)
        req.timeoutInterval = 20
        req.setValue("LiangYiJia", forHTTPHeaderField: "User-Agent")
        req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        let (data, _) = try await URLSession.shared.data(for: req)
        guard let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            throw UpdateError(L("The update source returned invalid JSON"))
        }
        if let msg = obj["message"] as? String {
            throw UpdateError("更新源：\(msg)")
        }
        guard let tag = obj["tag_name"] as? String, !tag.isEmpty else {
            throw UpdateError(L("The update source did not return a version"))
        }
        let latest = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
        let current = currentVersion()
        let assets = (obj["assets"] as? [[String: Any]]) ?? []
        // 先挑 universal dmg；没有就任意 dmg
        let pick = assets.first(where: { ($0["name"] as? String)?.hasSuffix("universal.dmg") == true })
            ?? assets.first(where: { ($0["name"] as? String)?.hasSuffix(".dmg") == true })
        return UpdateInfo(
            current: current,
            latest: latest,
            tag: tag,
            hasUpdate: versionNewer(latest, current),
            page: (obj["html_url"] as? String) ?? "",
            asset: (pick?["name"] as? String) ?? "",
            url: (pick?["browser_download_url"] as? String) ?? "",
            size: (pick?["size"] as? NSNumber)?.int64Value ?? 0,
            notes: (obj["body"] as? String) ?? ""
        )
    }

    // MARK: 下载并安装

    /// 点「下载并安装」：按启用通道的顺序尝试下载；成功就安装并重启。
    func downloadAndInstall() {
        guard !downloading, let info, info.hasUpdate else { return }
        guard !info.url.isEmpty else {
            status = L("This version has no installer for macOS")
            return
        }
        downloading = true
        progress = 0
        Task { [weak self] in
            guard let self else { return }
            let channels = UpdateSettings.channels.filter { $0.enabled }
            var lastError = L("All download channels failed")
            var success: (file: URL, channel: String)?
            for ch in channels {
                self.channelName = ch.name
                let cand = (ch.direct || ch.prefix.isEmpty) ? info.url : ch.prefix + info.url
                let baseStatus = String(format: L("Downloading via %@…"), ch.name)
                self.status = baseStatus
                self.progress = 0
                do {
                    guard let u = URL(string: cand) else { throw UpdateError(L("bad URL")) }
                    let expected = info.size
                    let tmp = try await Self.download(url: u, expected: expected) { [weak self] fraction, bps in
                        self?.progress = fraction
                        let pct = Int((fraction * 100).rounded())
                        let got = Double(expected) * fraction
                        // 进度文字：百分比 · 速度 · 已下/总量
                        self?.status = baseStatus
                            + String(format: " %d%% · %@ · %.2f / %.2f MB",
                                     pct, Self.speedText(bps), got / 1048576.0, Double(expected) / 1048576.0)
                    }
                    success = (tmp, ch.name)
                    break
                } catch {
                    lastError = "\(ch.name)：\(error.localizedDescription)"
                    self.status = String(format: L("%@ failed (%@), trying the next channel…"), ch.name, error.localizedDescription)
                }
            }
            guard let success else {
                self.downloading = false
                self.progress = nil
                self.status = String(format: L("Download failed: %@"), lastError)
                return
            }
            self.progress = 1
            self.status = String(format: L("Downloaded via %@. Installing and restarting…"), success.channel)
            self.install(file: success.file)
            self.downloading = false
        }
    }

    private enum DownloadFailure: Error {
        case status(Int)
    }

    /// 下到临时文件。`expected` 是 release 里写的字节数，对不上算失败（换下一通道）。
    /// 请求超时 12 秒：连不上 / 卡住超过 12 秒就放弃这条通道。
    private nonisolated static func download(url: URL, expected: Int64,
                                             onProgress: @escaping (Double, Double) -> Void) async throws -> URL {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = 12
        cfg.timeoutIntervalForResource = 600
        let session = URLSession(configuration: cfg)
        var req = URLRequest(url: url)
        req.setValue("LiangYiJia", forHTTPHeaderField: "User-Agent")
        let dest = FileManager.default.temporaryDirectory
            .appendingPathComponent("liangyijia-update-\(UUID().uuidString).dmg")

        return try await withCheckedThrowingContinuation { cont in
            let task = session.downloadTask(with: req) { tmp, resp, err in
                defer { session.invalidateAndCancel() }
                if let err {
                    cont.resume(throwing: err)
                    return
                }
                if let http = resp as? HTTPURLResponse, http.statusCode >= 400 {
                    cont.resume(throwing: UpdateError("HTTP \(http.statusCode)"))
                    return
                }
                guard let tmp else {
                    cont.resume(throwing: UpdateError(L("empty file")))
                    return
                }
                let size = ((try? FileManager.default.attributesOfItem(atPath: tmp.path)[.size]) as? NSNumber)?.int64Value ?? 0
                if expected > 0 && size != expected {
                    let msg = String(format: L("incomplete file (%@/%@ bytes)"), "\(size)", "\(expected)")
                    cont.resume(throwing: UpdateError(msg))
                    return
                }
                do {
                    try? FileManager.default.removeItem(at: dest)
                    try FileManager.default.moveItem(at: tmp, to: dest)
                    cont.resume(returning: dest)
                } catch {
                    cont.resume(throwing: error)
                }
            }
            task.resume()
            // 进度轮询：每 0.25 秒看一次 task.progress；顺带按两次采样之差算下载速度
            var lastBytes: Int64 = 0
            var lastAt = Date()
            func poll() {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                    if task.state == .running {
                        let got = task.countOfBytesReceived
                        let now = Date()
                        let dt = max(0.05, now.timeIntervalSince(lastAt))
                        let speed = max(0, Double(got - lastBytes) / dt)
                        lastBytes = got
                        lastAt = now
                        onProgress(task.progress.fractionCompleted, speed)
                        poll()
                    }
                }
            }
            poll()
        }
    }

    /// 单引号包裹 shell 参数（路径里万一有单引号也不炸）。
    private static func shQuote(_ s: String) -> String {
        "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    /// 用下载好的 dmg 替换当前 app 并重启。
    /// 做法和 Windows 一样：写一个 shell 脚本到临时目录，等本进程退出后挂载 dmg、替换 .app、重新打开。
    private func install(file: URL) {
        let appURL = Bundle.main.bundleURL
        guard appURL.pathExtension == "app" else {
            status = L("Could not locate the app bundle")
            return
        }
        let pid = ProcessInfo.processInfo.processIdentifier
        let script = FileManager.default.temporaryDirectory
            .appendingPathComponent("liangyijia-install-update-\(UUID().uuidString).sh")

        let logPath = FileManager.default.temporaryDirectory.appendingPathComponent("liangyijia-install.log").path
        let text = """
        #!/bin/sh
        # 安装日志（排查用）：~/Library/…/T/liangyijia-install.log
        exec >> \(Self.shQuote(logPath)) 2>&1
        echo "=== start pid=\(pid) dmg=\(file.path) app=\(appURL.path) ==="
        # 等老进程退出（它占着 app，退出了才换得掉）
        i=0
        while [ $i -lt 80 ]; do
          kill -0 \(pid) 2>/dev/null || break
          sleep 0.5
          i=$((i + 1))
        done
        MNT=$(/usr/bin/mktemp -d /tmp/liangyijia-mnt.XXXXXX)
        /usr/bin/hdiutil attach -nobrowse -noautoopen -mountpoint "$MNT" \(Self.shQuote(file.path))
        echo "attach exit=$?"
        APP=""
        for a in "$MNT"/*.app; do
          if [ -d "$a" ]; then APP="$a"; break; fi
        done
        echo "APP=[$APP]"
        if [ -n "$APP" ]; then
          /bin/rm -rf \(Self.shQuote(appURL.path))
          /bin/cp -R "$APP" \(Self.shQuote(appURL.path))
          echo "copy exit=$?"
        fi
        /usr/bin/hdiutil detach "$MNT" -quiet >/dev/null 2>&1
        /bin/rm -f \(Self.shQuote(file.path))
        /usr/bin/open \(Self.shQuote(appURL.path))
        echo "=== done ==="
        """
        do {
            try text.write(to: script, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        } catch {
            status = String(format: L("Install failed: %@"), error.localizedDescription)
            return
        }

        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/sh")
        p.arguments = [script.path]
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        do {
            try p.run()
        } catch {
            status = String(format: L("Install failed: %@"), error.localizedDescription)
            return
        }
        // 给脚本一点时间起来，然后退出，让它替换并重启
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
            NSApp.terminate(nil)
        }
    }
}
