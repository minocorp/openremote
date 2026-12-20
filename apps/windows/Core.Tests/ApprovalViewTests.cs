using Google.Protobuf;
using OpenRemote.Core.Screens;
using Openremote.Ipc.V1;
using Openremote.Ui.V1;
using DecideApproval = Openremote.Ui.V1.DecideApproval;

namespace OpenRemote.Core.Tests;

public sealed class ApprovalViewTests
{
    private static readonly ByteString First = ByteString.CopyFromUtf8("first-key-sha256");
    private static readonly ByteString Second = ByteString.CopyFromUtf8("second-key-sha256");

    [Fact]
    public void Each_approval_sentence_is_paired_with_the_request_it_decides()
    {
        var code = new ApprovalCode { Grouped = "482 913", Spoken = "Approval code 4 8 2 9 1 3" };
        var state = new AppState
        {
            Host = new HostStatus { ApprovalRequests = { new ApprovalRequest { KeySha256 = First }, new ApprovalRequest { KeySha256 = Second } } },
            Hosting = new HostingView
            {
                Approvals =
                {
                    new HostApproval { Title = "Alice’s iPad wants to connect", Code = code },
                    new HostApproval { Title = "Bob’s iPhone wants to connect" },
                },
            },
        };

        var approvals = ApprovalView.Of(state);

        Assert.Equal(
            new ApprovalView("Alice’s iPad wants to connect", code, Intents.Decide(First, true), Intents.Decide(First, false)),
            approvals[0]);
        Assert.Equal(("Bob’s iPhone wants to connect", new ApprovalCode()), (approvals[1].Title, approvals[1].Code));
        Assert.Equal(new DecideApproval { KeySha256 = Second, Approve = false }, approvals[1].Deny.DecideApproval);
    }

    [Fact]
    public void A_device_that_is_not_a_host_has_nothing_to_approve()
    {
        Assert.Empty(ApprovalView.Of(new AppState()));
        Assert.Empty(ApprovalView.Of(new AppState { Hosting = new HostingView { Approvals = { new HostApproval { Title = "orphan" } } } }));
    }
}
