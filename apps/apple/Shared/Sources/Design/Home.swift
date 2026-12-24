import SwiftUI

struct HomeContent: View {
    let state: AppState

    var body: some View {
        switch state.home {
        case .problem:
            ProblemView(callout: Callout(state.problem))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .grid:
            HomeGrid(state: state)
        case .pairing:
            PairingPanel(pairing: state.pairing)
                .frame(maxWidth: 360)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .empty:
            EmptyHome(hidden: state.hiddenMachines)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .unspecified, .UNRECOGNIZED:
            Color.clear
        }
    }
}

private struct EmptyHome: View {
    let hidden: [HiddenMachine]
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(spacing: Tokens.Space.xl) {
            if hidden.isEmpty {
                Text(verbatim: labels("home.empty"))
                    .font(.title3)
                    .multilineTextAlignment(.center)
            }
            HiddenMachineList(hidden: hidden)
                .frame(maxWidth: 360)
        }
        .padding(Tokens.Space.xxl)
    }
}

struct HiddenMachineList: View {
    let hidden: [HiddenMachine]
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels
    @State private var explained: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.s) {
            if !hidden.isEmpty {
                Text(verbatim: labels("home.hidden"))
                    .font(.headline)
                ForEach(hidden, id: \.id) { machine in
                    HiddenRow(machine: machine, explained: $explained)
                }
                Divider()
            }
            Button { store.send(.openHelp("home.install")) } label: { Text(verbatim: "다운로드 링크 복사") }
                .buttonStyle(.bordered)
                .controlSize(.large)
        }
    }
}

private struct HiddenRow: View {
    let machine: HiddenMachine
    @Binding var explained: String?

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.s) {
            Button {
                explained = explained == machine.id ? nil : machine.id
            } label: {
                HStack {
                    Text(verbatim: machine.name)
                    Spacer(minLength: Tokens.Space.m)
                    Text(verbatim: machine.reason)
                        .foregroundStyle(.secondary)
                    Image(systemName: "info.circle")
                        .foregroundStyle(.tint)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            if explained == machine.id {
                ProblemView(callout: Callout(machine)) { explained = nil }
            }
        }
    }
}

struct HomeGrid: View {
    let state: AppState
    @Environment(CoreStore.self) private var store
    @State private var explained: String?
    @State private var columns = 1
    @FocusState private var focused: String?

    var body: some View {
        ScrollView {
            LazyVGrid(
                columns: [
                    GridItem(
                        .adaptive(minimum: Tokens.Card.minWidth, maximum: Tokens.Card.maxWidth),
                        spacing: Tokens.Card.gap,
                        alignment: .top
                    )
                ],
                alignment: .leading,
                spacing: Tokens.Card.gap
            ) {
                ForEach(state.machines, id: \.id) { machine in
                    CardCell(
                        machine: machine,
                        callout: CardCallout(machine, explaining: explained == machine.id),
                        explained: $explained
                    )
                    .focusable()
                    .focused($focused, equals: machine.id)
                }
            }
            #if os(iOS)
            .padding(.vertical, Tokens.Space.l)
            .scenePadding(.horizontal)
            #else
            .padding(Tokens.Space.xl)
            #endif
            .onGeometryChange(for: Int.self) { proxy in
                GridFocus.columns(width: proxy.size.width - 2 * Tokens.Space.xl)
            } action: { columns = $0 }
            #if os(macOS)
            if !state.hiddenMachines.isEmpty {
                HiddenMachineList(hidden: state.hiddenMachines)
                    .frame(maxWidth: 420, alignment: .leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding([.horizontal, .bottom], Tokens.Space.xl)
            }
            #endif
        }
        .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow]) { press in
            focused = GridFocus.move(from: focused, key: press.key, in: state.machines.map(\.id), columns: columns)
            return .handled
        }
        .onAppear { focused = GridFocus.initial(state.machines.map(\.id)) }
        .onChange(of: focused) { _, machine in store.send(.focus(machine ?? "")) }
    }
}

struct CardCallout: Equatable, Sendable {
    let callout: Callout
    let close: Intent?
}

extension CardCallout {
    init?(_ machine: Machine, explaining: Bool) {
        if machine.hasEnding {
            self.init(callout: Callout(machine.ending.cause), close: machine.ending.dismiss)
        } else if explaining, machine.hasProblem {
            self.init(callout: Callout(machine.problem), close: nil)
        } else {
            return nil
        }
    }
}

private struct CardCell: View {
    let machine: Machine
    let callout: CardCallout?
    @Binding var explained: String?
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.m) {
            MachineCard(machine: machine, note: note)
                .modifier(ZoomSource(machine: machine.id))
                .onTapGesture(perform: tap)
                .onKeyPress(.return) {
                    tap()
                    return .handled
                }
                .onHover { inside in store.send(.focus(inside ? machine.id : "")) }
                .accessibilityAction(named: labels("home.connect"), tap)
                .contextMenu { CardMenuItems(machine: machine) }
            if let callout, let remedy = callout.callout.remedy {
                Button(remedy.text) { if store.perform(remedy) == .finished { close() } }
                    .buttonStyle(.bordered)
                    .transition(.opacity)
            }
        }
    }

    private var note: String? {
        callout.map { found in
            ["가 ", "이 ", "는 ", "은 "].reduce(found.callout.title) { $0.replacingOccurrences(of: machine.name + $1, with: "") }
        }
    }

    private func close() {
        if let intent = callout?.close {
            store.send(intent)
        }
        explained = nil
    }

    private func tap() {
        if machine.hasEnding, machine.ending.cause.hasRemedy {
            _ = store.perform(machine.ending.cause.remedy)
        } else if machine.hasProblem {
            explained = machine.id
        } else if machine.hasPrimaryAction {
            store.send(machine.primaryAction)
        }
    }
}

private struct CardMenuItems: View {
    let machine: Machine
    @Environment(CoreStore.self) private var store
    @Environment(\.labels) private var labels

    var body: some View {
        let menu = machine.menu
        Text(verbatim: machine.card.status)
        if menu.hasViewOnly {
            Button(labels("card.menu.view_only")) { store.send(menu.viewOnly) }
        }
        if menu.hasForgetHostKey {
            Button(labels("card.menu.forget_host_key")) { store.send(menu.forgetHostKey) }
        }
        if menu.hasForgetMachine {
            Button(labels("card.menu.forget_machine"), role: .destructive) { store.send(menu.forgetMachine) }
        }
    }
}

enum GridFocus {
    static func columns(width: CGFloat) -> Int {
        max(1, Int((width + Tokens.Card.gap) / (Tokens.Card.minWidth + Tokens.Card.gap)))
    }

    static func initial(_ machines: [String]) -> String? {
        machines.count == 1 ? machines.first : nil
    }

    static func move(from current: String?, key: KeyEquivalent, in machines: [String], columns: Int) -> String? {
        guard let first = machines.first else { return nil }
        guard let current, let index = machines.firstIndex(of: current) else { return first }
        let step =
            switch key {
            case .leftArrow: -1
            case .rightArrow: 1
            case .upArrow: -columns
            case .downArrow: columns
            default: 0
            }
        return machines[min(max(index + step, 0), machines.count - 1)]
    }
}

#Preview("Home") {
    let store = CoreFactory.preview("home-many")
    HomeContent(state: store.state)
        .environment(store)
        .frame(width: 900, height: 600)
}

#Preview("Nobody else yet") {
    let store = CoreFactory.preview("home-unreachable")
    HomeContent(state: store.state)
        .environment(store)
        .frame(width: 900, height: 600)
}
