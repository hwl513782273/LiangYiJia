import Foundation

/// 一条下载通道：镜像前缀（直连时不加前缀）。
/// 调用时机：Updater 下载更新包时按顺序尝试；设置窗口里编辑、排序、启停。
struct UpdateChannel: Codable, Identifiable, Equatable {
    var id: String
    var name: String
    var prefix: String
    var enabled: Bool
    var builtin: Bool
    var direct: Bool
}

/// 更新相关设置，存在 UserDefaults 里（和「一直显示」等开关同一个地方）。
/// 对应 Windows 版 settings.json 里的 channels / peek 字段。
enum UpdateSettings {
    /// 更新源固定指向我们自己的仓库（GitHub Releases）。
    static let repo = "hwl513782273/LiangYiJia"

    /// 内置下载通道：顺序即优先级，默认和 Windows 版（也是界面上的四条）一致。
    static let defaultChannels: [UpdateChannel] = [
        UpdateChannel(id: "ghfast", name: "ghfast.top", prefix: "https://ghfast.top/", enabled: true, builtin: true, direct: false),
        UpdateChannel(id: "ghproxy", name: "gh-proxy.com", prefix: "https://gh-proxy.com/", enabled: true, builtin: true, direct: false),
        UpdateChannel(id: "ghnet", name: "ghproxy.net", prefix: "https://ghproxy.net/", enabled: true, builtin: true, direct: false),
        UpdateChannel(id: "direct", name: "GitHub 直连", prefix: "", enabled: true, builtin: true, direct: true),
    ]

    private static let channelsKey = "updateChannels"
    private static let peekKey = "peekSeconds"

    /// 下载通道（顺序即优先级）。坏配置 / 一条启用的都没有时退回内置默认。
    static var channels: [UpdateChannel] {
        get {
            guard let data = UserDefaults.standard.data(forKey: channelsKey),
                  let list = try? JSONDecoder().decode([UpdateChannel].self, from: data),
                  !list.isEmpty,
                  list.contains(where: { $0.enabled })
            else { return defaultChannels }
            return list
        }
        set {
            // 至少保留一个启用的通道
            guard newValue.contains(where: { $0.enabled }) else { return }
            if let data = try? JSONEncoder().encode(newValue) {
                UserDefaults.standard.set(data, forKey: channelsKey)
            }
        }
    }

    /// 没开「一直显示」时，复制内容后线出现几秒（1～5）。默认 3 秒（原来写死 2.5 + 0.5 收回）。
    static var peekSeconds: Int {
        get {
            let v = UserDefaults.standard.integer(forKey: peekKey)
            return (1...5).contains(v) ? v : 3
        }
        set {
            UserDefaults.standard.set(min(5, max(1, newValue)), forKey: peekKey)
        }
    }
}
