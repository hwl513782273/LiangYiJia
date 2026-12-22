import AppKit
import Combine
import SwiftUI

/// 设置窗口的数据源：读写 UpdateSettings，并持有 Updater。
/// 调用时机：AppDelegate 打开设置窗口时创建一次，之后复用。
@MainActor
final class SettingsModel: ObservableObject {
    @Published var peekSeconds: Int = UpdateSettings.peekSeconds
    @Published var channels: [UpdateChannel] = UpdateSettings.channels
    @Published var notice: String = ""
    let updater = Updater()

    /// 改「复制后显示几秒」（1～5）。
    func setPeek(_ v: Int) {
        peekSeconds = min(5, max(1, v))
        UpdateSettings.peekSeconds = peekSeconds
    }

    func move(_ index: Int, by delta: Int) {
        let j = index + delta
        guard j >= 0, j < channels.count else { return }
        var list = channels
        list.swapAt(index, j)
        apply(list)
    }

    func toggle(_ index: Int, on: Bool) {
        guard index >= 0, index < channels.count else { return }
        var list = channels
        list[index].enabled = on
        if !list.contains(where: { $0.enabled }) {
            notice = L("Keep at least one channel enabled")
            return
        }
        apply(list)
    }

    func remove(_ index: Int) {
        var list = channels
        list.remove(at: index)
        if !list.contains(where: { $0.enabled }) {
            notice = L("Keep at least one channel enabled")
            return
        }
        apply(list)
    }

    func add(name: String, prefix raw: String) {
        var prefix = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        var nm = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if prefix.isEmpty {
            notice = L("Please enter a mirror prefix")
            return
        }
        if !(prefix.lowercased().hasPrefix("http://") || prefix.lowercased().hasPrefix("https://")) {
            notice = L("Mirror prefix must start with http:// or https://")
            return
        }
        if !prefix.hasSuffix("/") { prefix += "/" }
        if nm.isEmpty { nm = URL(string: prefix)?.host ?? prefix }
        var list = channels
        list.append(UpdateChannel(
            id: "custom-\(UUID().uuidString.prefix(8).lowercased())",
            name: nm, prefix: prefix, enabled: true, builtin: false, direct: false
        ))
        apply(list)
        notice = String(format: L("Added mirror: %@"), nm)
    }

    private func apply(_ list: [UpdateChannel]) {
        notice = ""
        channels = list
        UpdateSettings.channels = list
    }
}

/// 设置窗口界面。只放 1.2.0 新增的东西：
/// 复制后显示秒数（1～5）、更新（检查 / 下载 / 安装）、下载通道排序与管理。
/// 其他开关（一直显示、保留张数、声音、登录时打开…）还在菜单栏里。
struct SettingsView: View {
    @ObservedObject var model: SettingsModel
    @ObservedObject var updater: Updater
    @State private var newName = ""
    @State private var newPrefix = ""

    init(model: SettingsModel) {
        self.model = model
        _updater = ObservedObject(wrappedValue: model.updater)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                updateSection
                channelSection
            }
            .padding(18)
        }
        .frame(minWidth: 720, minHeight: 380)
    }

    // MARK: 更新

    private var updateSection: some View {
        GroupBox(label: SectionTitle(L("Updates"))) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 4) {
                    Text(L("Update source:")).font(.system(size: 11)).foregroundColor(.secondary)
                    Link("github.com/" + UpdateSettings.repo,
                         destination: URL(string: "https://github.com/\(UpdateSettings.repo)/releases")!)
                        .font(.system(size: 11))
                }

                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(String(format: L("Current version %@"), Updater.currentVersion()))
                            .font(.system(size: 13))
                        if !updater.status.isEmpty {
                            Text(updater.status)
                                .font(.system(size: 11)).foregroundColor(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    Spacer()
                    Button(L("Check for Updates")) { updater.check() }
                        .disabled(updater.checking || updater.downloading)
                }

                if let info = updater.info, info.hasUpdate {
                    Divider()
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(String(format: L("New version %@"), info.tag))
                                .font(.system(size: 13, weight: .semibold))
                            Spacer()
                            if !info.asset.isEmpty {
                                Text("\(info.asset) · " + String(format: "%.2f MB", Double(info.size) / 1048576.0))
                                    .font(.system(size: 11)).foregroundColor(.secondary)
                            }
                        }
                        ScrollView {
                            Text(info.notes.isEmpty ? L("(no release notes)") : info.notes)
                                .font(.system(size: 12))
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 120)
                        .padding(8)
                        .background(Color(nsColor: .textBackgroundColor))
                        .cornerRadius(6)

                        HStack(spacing: 10) {
                            Button(L("Download and install")) { updater.downloadAndInstall() }
                                .disabled(updater.downloading)
                            if updater.downloading, let p = updater.progress {
                                ProgressView(value: p).frame(width: 180)
                            }
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    // MARK: 下载通道

    private var channelSection: some View {
        GroupBox(label: SectionTitle(L("Download channels (order is priority)"))) {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(model.channels.enumerated()), id: \.element.id) { idx, c in
                    HStack(spacing: 6) {
                        Button("▲") { model.move(idx, by: -1) }
                            .disabled(idx == 0).buttonStyle(.borderless)
                        Button("▼") { model.move(idx, by: 1) }
                            .disabled(idx == model.channels.count - 1).buttonStyle(.borderless)
                        Text("\(idx + 1)")
                            .font(.system(size: 11)).foregroundColor(.secondary)
                            .frame(width: 16, alignment: .trailing)
                        Text(c.name).font(.system(size: 12, design: .monospaced))
                        if c.builtin { Tag(L("Built in")) }
                        Tag(c.direct ? L("Direct") : L("Mirror"))
                        Spacer()
                        if !c.builtin {
                            Button("✕") { model.remove(idx) }.buttonStyle(.borderless)
                        }
                        Toggle("", isOn: Binding(get: { c.enabled }, set: { model.toggle(idx, on: $0) }))
                            .labelsHidden()
                            .toggleStyle(SwitchToggleStyle())
                    }
                    .padding(.vertical, 2)
                }

                Divider()

                HStack(spacing: 8) {
                    TextField(L("Name (optional)"), text: $newName)
                        .textFieldStyle(RoundedBorderTextFieldStyle())
                        .frame(width: 150)
                    TextField(L("Prefix, e.g. https://ghproxy.net/"), text: $newPrefix)
                        .textFieldStyle(RoundedBorderTextFieldStyle())
                    Button(L("Add")) {
                        model.add(name: newName, prefix: newPrefix)
                        newName = ""
                        newPrefix = ""
                    }
                }

                if !model.notice.isEmpty {
                    Text(model.notice).font(.system(size: 11)).foregroundColor(.orange)
                }

                Text(L("Channels are tried from top to bottom: if one errors, stalls for more than 12 seconds, or delivers an incomplete file, the next one is used. Built-in channels can only be disabled, not removed; custom mirrors can be removed. Keep at least one channel enabled."))
                    .font(.system(size: 11)).foregroundColor(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(8)
        }
    }
}

/// 段落标题（GroupBox 的 label）。
struct SectionTitle: View {
    let text: String
    init(_ t: String) { text = t }
    var body: some View {
        Text(text).font(.system(size: 13, weight: .semibold))
    }
}

/// 小标签（内置 / 镜像 / 直连）。
struct Tag: View {
    let text: String
    init(_ t: String) { text = t }
    var body: some View {
        Text(text)
            .font(.system(size: 10))
            .foregroundColor(.secondary)
            .padding(.horizontal, 6).padding(.vertical, 2)
            .overlay(
                RoundedRectangle(cornerRadius: 999)
                    .stroke(Color.secondary.opacity(0.35), lineWidth: 1)
            )
    }
}
