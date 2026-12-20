using Openremote.Ipc.V1;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Screens;

public sealed record ApprovalView(string Title, ApprovalCode Code, Intent Approve, Intent Deny)
{
    public static IReadOnlyList<ApprovalView> Of(AppState state) =>
        [.. ((IEnumerable<HostApproval>?)state.Hosting?.Approvals ?? [])
            .Zip((IEnumerable<ApprovalRequest>?)state.Host?.ApprovalRequests ?? [])
            .Select(pair => new ApprovalView(
                pair.First.Title,
                pair.First.Code ?? new ApprovalCode(),
                Intents.Decide(pair.Second.KeySha256, true),
                Intents.Decide(pair.Second.KeySha256, false)))];
}
