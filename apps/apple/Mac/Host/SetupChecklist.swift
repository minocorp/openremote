import SwiftUI

struct SetupChecklist: View {
    let items: [SetupItem]
    let run: (Intent) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.xl) {
            ForEach(items, id: \.step) { item in
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.m) {
                    Group {
                        if item.done {
                            Image(systemName: "checkmark").foregroundStyle(.tint)
                        } else {
                            Text((items.firstIndex { $0.step == item.step } ?? 0) + 1, format: .number).foregroundStyle(.secondary)
                        }
                    }
                    .font(.title3.bold().monospacedDigit())
                    .frame(width: 18, alignment: .leading)
                    VStack(alignment: .leading, spacing: Tokens.Space.xs) {
                        Text(verbatim: item.title)
                            .font(.headline)
                        if !item.done {
                            Text(verbatim: sentence(item))
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    Spacer(minLength: Tokens.Space.m)
                    if !item.done {
                        if item.step == next {
                            Button(item.button) { run(item.action) }
                                .buttonStyle(.borderedProminent)
                                .keyboardShortcut(.defaultAction)
                        } else {
                            Button(item.button) { run(item.action) }
                        }
                    }
                }
            }
        }
    }

    private var next: SetupStep? {
        items.first { !$0.done }?.step
    }

    private func sentence(_ item: SetupItem) -> String {
        switch item.step {
        case .screenPermission: "이 Mac 화면을 보여 주는 데 필요해요. 설정 목록에서 OpenRemote를 켜세요"
        case .inputPermission: "다른 기기에서 클릭하고 입력하는 데 필요해요. OpenRemote를 추가하고 ‘시스템 보호 기능 오버라이드’를 누르세요"
        default: item.sentence
        }
    }
}
