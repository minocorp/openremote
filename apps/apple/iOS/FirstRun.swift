import SwiftUI

struct FirstRun: View {
    @Environment(\.labels) private var labels

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.xl) {
            Step(number: 1, text: "\(UIDevice.current.userInterfaceIdiom == .pad ? "iPad와" : "iPhone과") 컴퓨터 양쪽에서 같은 계정으로 Tailscale을 켜세요") {
                Link(destination: URL(string: "https://tailscale.com/download")!) { Text(verbatim: "Tailscale 받기") }
            }
            Step(number: 2, text: "연결할 컴퓨터에 OpenRemote를 설치하세요") {
                ShareLink(item: URL(string: "https://github.com/minocorp/openremote/releases/latest")!) {
                    Text(verbatim: "다운로드 링크 보내기")
                }
            }
            Step(number: 3, text: "그 컴퓨터의 OpenRemote에서 ‘iPhone·iPad 연결’을 누르면 코드가 나와요") {
                EmptyView()
            }
            Spacer()
            VStack(spacing: Tokens.Space.m) {
                Button {} label: {
                    Label("QR 코드 스캔", systemImage: "qrcode.viewfinder")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.glassProminent)
                .controlSize(.extraLarge)
                Button {} label: { Text(verbatim: "컴퓨터 이름 입력") }
                    .frame(minHeight: 44)
            }
        }
        .frame(maxWidth: 440, maxHeight: 640)
        .scenePadding(.horizontal)
        .padding(.top, Tokens.Space.l)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: UIDevice.current.userInterfaceIdiom == .pad ? .center : .top)
    }
}

private struct Step<Action: View>: View {
    let number: Int
    let text: String
    @ViewBuilder let action: Action

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.m) {
            Text(number, format: .number)
                .font(.title3.bold().monospacedDigit())
                .foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: Tokens.Space.s) {
                Text(verbatim: text)
                    .font(.title3)
                    .fixedSize(horizontal: false, vertical: true)
                action
            }
        }
    }
}
