import SwiftUI

struct SessionToolButtons: View {
    let session: Session

    var body: some View {
        let tools = session.tools
        if !tools.display.isEmpty {
            DisplayTool(session: session)
        }
        if tools.keyboard {
            KeyboardTool(session: session)
        }
        if tools.viewOnly {
            ViewOnlyMark()
        }
        if !tools.files.isEmpty {
            FilesTool(session: session)
        }
        if session.hasNotice {
            ConnectionTool(session: session)
        }
    }
}

struct SessionCapsule: View {
    let session: Session
    var showsPaste = false
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        HStack(spacing: Tokens.Space.l) {
            SessionToolButtons(session: session)
            if showsPaste {
                PasteButton(payloadType: String.self) { strings in
                    store.send(.paste(session.id, text: strings.joined(separator: "\n")))
                }
                .labelStyle(.iconOnly)
                .accessibilityLabel(labels("session.tools.paste"))
            }
            Button(labels("session.tools.disconnect")) { store.send(session.close) }
        }
        .buttonStyle(.borderless)
        .padding(.horizontal, Tokens.Space.l)
        .padding(.vertical, Tokens.Space.s)
        .background(.regularMaterial, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(labels("session.toolbar"))
    }
}

private struct DisplayTool: View {
    let session: Session
    @Environment(CoreStore.self) private var store

    var body: some View {
        let tools = session.tools
        Menu {
            ForEach(session.displays, id: \.id) { display in
                Button(display.name) { store.send(.switchDisplay(session.id, to: display.id)) }
            }
        } label: {
            HStack(spacing: Tokens.Space.xs) {
                Image(systemName: "display")
                if tools.displayNumber > 0 {
                    Text(verbatim: String(tools.displayNumber))
                        .font(.caption.monospacedDigit())
                }
            }
        }
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(tools.display)
    }
}

private struct KeyboardTool: View {
    let session: Session
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        Menu {
            Toggle(labels("session.tools.full_keyboard"), isOn: fullKeyboard)
            Toggle(labels("keyboard.swap_command_control"), isOn: swap)
            Toggle(labels("keyboard.caps_lock_switches_input"), isOn: capsLock)
            if session.ctrlAltDel {
                Button(labels("keyboard.send_ctrl_alt_del")) { store.send(.ctrlAltDel(session.id)) }
            }
        } label: {
            Image(systemName: "keyboard")
                .symbolVariant(session.fullKeyboard ? .fill : .none)
        }
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(labels("session.tools.keyboard"))
    }

    private var fullKeyboard: Binding<Bool> {
        Binding(get: { session.fullKeyboard }, set: { store.send(.fullKeyboard(session.id, on: $0)) })
    }

    private var swap: Binding<Bool> {
        Binding(
            get: { session.keyboard.swapCommandControl },
            set: { on in
                var prefs = session.keyboard
                prefs.swapCommandControl = on
                store.send(.keyboardPrefs(session.machine, prefs))
            }
        )
    }

    private var capsLock: Binding<Bool> {
        Binding(
            get: { session.keyboard.capsLockSwitchesInput },
            set: { on in
                var prefs = session.keyboard
                prefs.capsLockSwitchesInput = on
                store.send(.keyboardPrefs(session.machine, prefs))
            }
        )
    }
}

private struct ViewOnlyMark: View {
    @Environment(\.labels) private var labels

    var body: some View {
        Image(systemName: "eye")
            .accessibilityLabel(labels("session.tools.view_only"))
    }
}

private struct FilesTool: View {
    let session: Session
    @State private var open = false

    var body: some View {
        let tools = session.tools
        Button {
            open = true
        } label: {
            Image(systemName: "folder")
                .overlay(alignment: .topTrailing) {
                    if tools.filesBadge > 0 {
                        Text(verbatim: String(tools.filesBadge))
                            .font(.caption2.bold().monospacedDigit())
                            .foregroundStyle(.white)
                            .padding(.horizontal, Tokens.Space.xs)
                            .background(Color.accentColor, in: .capsule)
                            .offset(x: Tokens.Space.s, y: -Tokens.Space.s)
                    }
                }
        }
        .accessibilityLabel(tools.files)
        .popover(isPresented: $open, arrowEdge: .bottom) {
            FilesPanel(session: session)
                .presentationCompactAdaptation(.popover)
        }
    }
}

struct FilesPanel: View {
    let session: Session
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var choosingFolder = false
    @State private var choosingFiles = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.s) {
            if !session.incoming.isEmpty {
                Text(verbatim: labels("session.files.header"))
                    .font(.headline)
                ForEach(Array(session.incoming.enumerated()), id: \.offset) { _, row in
                    IncomingRow(row: row)
                }
                Button(labels("session.files.receive_all")) { choosingFolder = true }
                    .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder]) { result in
                        if case .success(let folder) = result {
                            store.send(.receiveFiles(session.id, into: folder.path(percentEncoded: false)))
                        }
                    }
            }
            if session.hasFilesProgress {
                FilesProgressRow(progress: session.filesProgress)
            }
            ForEach(session.transfers.filter { !$0.title.isEmpty }, id: \.id) { transfer in
                Text(verbatim: transfer.title)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Divider()
            Button(labels("session.files.send")) { choosingFiles = true }
                .fileImporter(isPresented: $choosingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) {
                    result in
                    if case .success(let files) = result {
                        store.send(.sendFiles(session.id, paths: files.map { $0.path(percentEncoded: false) }))
                    }
                }
        }
        .buttonStyle(.borderless)
        .padding(Tokens.Space.l)
        .frame(width: 320)
    }
}

private struct IncomingRow: View {
    let row: FileRow

    var body: some View {
        HStack {
            Image(systemName: row.size.isEmpty ? "folder" : "doc")
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(verbatim: row.name)
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer(minLength: Tokens.Space.m)
            Text(verbatim: row.size)
                .foregroundStyle(.secondary)
                .monospacedDigit()
        }
    }
}

private struct FilesProgressRow: View {
    let progress: FilesProgress

    var body: some View {
        Text(verbatim: progress.title)
            .font(.callout)
        ProgressView(value: Double(progress.doneBytes), total: Double(max(progress.totalBytes, 1)))
            .accessibilityLabel(progress.title)
    }
}

private struct ConnectionTool: View {
    let session: Session
    @Environment(\.labels) private var labels
    @State private var open = false

    var body: some View {
        Button {
            open = true
        } label: {
            Image(systemName: "cellularbars")
                .overlay(alignment: .topTrailing) {
                    if session.hasNotice {
                        Circle()
                            .fill(Color.accentColor)
                            .frame(width: Tokens.Space.s, height: Tokens.Space.s)
                            .offset(x: Tokens.Space.xs, y: -Tokens.Space.xs)
                    }
                }
        }
        .accessibilityLabel(labels("session.tools.connection"))
        .popover(isPresented: $open, arrowEdge: .bottom) {
            ConnectionPanel(session: session)
                .presentationCompactAdaptation(.popover)
        }
    }
}

private struct ConnectionPanel: View {
    let session: Session
    @Environment(\.labels) private var labels
    @AppStorage(StatsOverlay.key) private var overlay = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.m) {
            StatsList(session: session)
            Divider()
            Toggle(labels("session.connection.overlay"), isOn: $overlay)
        }
        .padding(Tokens.Space.l)
        .frame(width: 300)
    }
}

#Preview("Files") {
    let store = CoreFactory.preview("session-files")
    if let session = store.state.sessions.first {
        FilesPanel(session: session)
            .environment(store)
    }
}
