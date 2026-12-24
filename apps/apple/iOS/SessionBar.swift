import SwiftUI
import UIKit

struct SessionBar: View {
    let session: Session
    let vertical: Bool
    @Binding var trackpad: Bool
    @Environment(CoreStore.self) private var store
    @State private var zoom = Zoom.shared

    var ended: EndCause?
    var dismiss: Intent?

    private var leave: String {
        ended != nil ? "닫기" : live ? "끊기" : "취소"
    }

    private func close() {
        store.send(dismiss ?? session.close)
    }

    private var live: Bool {
        ended == nil && streaming
    }

    private var streaming: Bool {
        session.phase.phase == .streaming(.init())
    }

    var body: some View {
        let layout = vertical ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
        layout {
            if vertical {
                Button { close() } label: { Text(verbatim: leave).frame(width: 52, height: 48).contentShape(.rect) }
                    .glassEffect(.regular.interactive(), in: .capsule)
            } else {
                Button(role: .cancel) { close() } label: { Text(verbatim: leave) }
                    .buttonStyle(.glass)
                    .controlSize(.large)
            }
            Spacer()
            if ended == nil, !live, !vertical, session.phase.phase != .awaitingApproval(.init()) {
                Late {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text(verbatim: session.stage.text).font(.body)
                    }
                    .padding(.trailing, 6)
                }
            }
            if live {
                let group = vertical ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
                group {
                    if zoom.on {
                        Button { zoom.reset() } label: { Tool(symbol: "arrow.down.right.and.arrow.up.left") }
                            .accessibilityLabel("원래 크기")
                    }
                    Button {
                        zoom.reset()
                        Assist.shared.overview()
                    } label: { Tool(symbol: "rectangle.3.group") }
                        .accessibilityLabel("모든 창")
                    Button { zoom.panel = true } label: { Tool(symbol: "ellipsis") }
                        .accessibilityLabel("더 보기")
                    Button { SoftKeyboard.toggle() } label: { Tool(symbol: "keyboard") }
                        .accessibilityLabel("키보드")
                }
                .glassEffect(.regular.interactive(), in: .capsule)
            }
        }
        .foregroundStyle(.white)
        .sheet(isPresented: Bindable(zoom).panel) {
            MorePanel(session: session, trackpad: $trackpad)
                .presentationDetents([.height(390)])
                .presentationBackgroundInteraction(.enabled)
                .presentationDragIndicator(.visible)
        }
    }
}

struct MorePanel: View {
    let session: Session
    @Binding var trackpad: Bool
    @AppStorage("size") private var size = 640
    @State private var details = false
    @State private var files = false
    @State private var gestures = false
    @Environment(CoreStore.self) private var store

    var body: some View {
        List {
            Section {
                Picker("화면 크기", selection: $size) {
                    Text(verbatim: "크게").tag(512)
                    Text(verbatim: "기본").tag(640)
                    Text(verbatim: "작게").tag(800)
                }
                .pickerStyle(.segmented)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
                .onChange(of: size) { _, width in Assist.shared.base(width) }
            } header: {
                Text(verbatim: "화면 크기")
            }
            Section {
                if session.displays.count > 1 {
                    Picker("모니터", selection: display) {
                        ForEach(session.displays, id: \.id) { Text(verbatim: $0.name).tag($0.id) }
                    }
                }
                Button { files = true } label: {
                    LabeledContent("파일 주고받기") { Image(systemName: "chevron.right").font(.footnote.bold()).foregroundStyle(.tertiary) }
                }
                Toggle("트랙패드로 조작", isOn: $trackpad)
                Button { gestures = true } label: {
                    LabeledContent("손가락 조작 방법") { Image(systemName: "chevron.right").font(.footnote.bold()).foregroundStyle(.tertiary) }
                }
                DisclosureGroup(isExpanded: $details) {
                    StatsList(session: session).font(.subheadline)
                } label: {
                    LabeledContent("연결", value: "좋음")
                }
            }
        }
        .listSectionSpacing(16)
        .contentMargins(.top, 24, for: .scrollContent)
        .foregroundStyle(.primary)
        .sheet(isPresented: $gestures) { Gestures().presentationDetents([.medium]) }
        .sheet(isPresented: $files) {
            FilesPanel(session: session)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .padding(.top, Tokens.Space.l)
                .presentationDetents([.medium])
        }
    }

    private var display: Binding<UInt32> {
        Binding(get: { session.activeDisplay }, set: { store.send(.switchDisplay(session.id, to: $0)) })
    }
}

private struct Gestures: View {
    var body: some View {
        List {
            LabeledContent("누르기") { Text(verbatim: "클릭").foregroundStyle(.primary) }
            LabeledContent("쓸기") { Text(verbatim: "스크롤").foregroundStyle(.primary) }
            LabeledContent("길게 누르기") { Text(verbatim: "오른쪽 클릭").foregroundStyle(.primary) }
            LabeledContent("길게 누른 채 움직이기") { Text(verbatim: "끌기, 글자 선택").foregroundStyle(.primary) }
            LabeledContent("두 손가락 벌리기") { Text(verbatim: "확대").foregroundStyle(.primary) }
        }
        .contentMargins(.top, 24, for: .scrollContent)
    }
}

private struct Tool: View {
    let symbol: String

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 18, weight: .medium))
            .frame(width: 52, height: 48)
            .contentShape(.rect)
    }
}

@MainActor
@Observable
final class KeyRowModel {
    static let shared = KeyRowModel()
    enum Hold { case once, locked }
    var held: [UIKeyboardHIDUsage: Hold] = [:]

    var active: Bool {
        !held.isEmpty
    }

    func tap(_ key: UIKeyboardHIDUsage) {
        switch held[key] {
        case nil: held[key] = .once
        case .once: held[key] = .locked
        case .locked: held[key] = nil
        }
    }

    func take() -> [UIKeyboardHIDUsage] {
        let keys = Array(held.keys)
        held = held.filter { $0.value == .locked }
        return keys
    }
}

struct KeyRow: View {
    @State private var model = KeyRowModel.shared

    var body: some View {
        HStack(spacing: 5) {
            ScrollView(.horizontal) {
                HStack(spacing: 4) {
                    key("esc", .keyboardEscape)
                    key("tab", .keyboardTab)
                    modifier("control", .keyboardLeftControl, "Control")
                    modifier("option", .keyboardLeftAlt, "Option")
                    modifier("command", .keyboardLeftGUI, "Command")
                    arrow("arrow.left", .keyboardLeftArrow, "왼쪽")
                    arrow("arrow.down", .keyboardDownArrow, "아래")
                    arrow("arrow.up", .keyboardUpArrow, "위")
                    arrow("arrow.right", .keyboardRightArrow, "오른쪽")
                    modifier("shift", .keyboardLeftShift, "Shift")
                    Button { UIPasteboard.general.string.map { SoftKeyboard.surface?.insertText($0) } } label: {
                        Cap(width: 76) { Text(verbatim: "붙여넣기").font(.system(size: 15)) }
                    }
                    ForEach(1..<13) { n in key("F\(n)", UIKeyboardHIDUsage(rawValue: 57 + n)!) }
                }
            }
            .scrollIndicators(.hidden)
            .clipShape(.rect(cornerRadius: 8))
            Button { SoftKeyboard.show(false) } label: {
                Image(systemName: "keyboard.chevron.compact.down").font(.system(size: 17)).frame(width: 40, height: 42)
            }
            .accessibilityLabel("키보드 닫기")
        }
        .buttonStyle(.plain)
        .padding(5)
        .background(Color(white: 0.16), in: .rect(cornerRadius: 14))
        .padding(.horizontal, 5)
        .padding(.bottom, 5)
    }

    private func key(_ text: String, _ usage: UIKeyboardHIDUsage) -> some View {
        Button { SoftKeyboard.surface?.press(usage) } label: { Cap { Text(verbatim: text).font(.system(size: 15)) } }
    }

    private func arrow(_ symbol: String, _ usage: UIKeyboardHIDUsage, _ name: String) -> some View {
        Button { SoftKeyboard.surface?.press(usage) } label: { Cap { Image(systemName: symbol).font(.system(size: 14)) } }
            .buttonRepeatBehavior(.enabled)
            .accessibilityLabel(name)
    }

    private func modifier(_ symbol: String, _ usage: UIKeyboardHIDUsage, _ name: String) -> some View {
        let hold = model.held[usage]
        return Button { model.tap(usage) } label: {
            Cap(on: hold != nil) {
                Image(systemName: symbol).font(.system(size: 15))
                    .overlay(alignment: .bottom) {
                        if hold == .locked { Capsule().frame(width: 14, height: 2).offset(y: 7) }
                    }
            }
        }
        .accessibilityLabel(name)
        .accessibilityValue(hold == .locked ? "고정됨" : hold == .once ? "다음 키에 적용" : "")
    }

    static let view: UIView = {
        let host = UIHostingController(rootView: KeyRow())
        let input = UIInputView(frame: CGRect(x: 0, y: 0, width: 0, height: 58), inputViewStyle: .keyboard)
        host.view.backgroundColor = .clear
        host.view.frame = input.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        input.addSubview(host.view)
        return input
    }()
}

private struct Cap<Content: View>: View {
    var on = false
    var width: CGFloat = 32.5
    @ViewBuilder let content: Content

    var body: some View {
        content
            .foregroundStyle(on ? AnyShapeStyle(.white) : AnyShapeStyle(.white))
            .frame(width: width, height: 42)
            .background(on ? AnyShapeStyle(.blue) : AnyShapeStyle(Color(white: 0.32)), in: .rect(cornerRadius: 8))
            .contentShape(.rect)
    }
}

@MainActor
enum SoftKeyboard {
    static weak var surface: SurfaceView?

    static func toggle() {
        show(surface?.isFirstResponder != true)
    }

    static func show(_ shown: Bool) {
        surface?.type(shown)
    }
}
