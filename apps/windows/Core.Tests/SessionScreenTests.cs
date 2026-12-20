using Google.Protobuf.WellKnownTypes;
using OpenRemote.Core.Screens;
using OpenRemote.Core.Tests.Support;
using Openremote.Ui.V1;
using Openremote.Wire.V1;

namespace OpenRemote.Core.Tests;

public sealed class SessionScreenTests
{
    [Fact]
    public void A_session_is_backed_by_the_last_screen_the_core_attached()
    {
        var session = Streaming();
        session.Title = "Mac mini";
        session.ThumbnailPath = "/tmp/mac.png";

        var screen = new SessionScreen(session);

        Assert.Same(session, screen.View);
        Assert.Equal("/tmp/mac.png", screen.Thumbnail);
    }

    [Fact]
    public void A_session_without_a_last_screen_has_no_backdrop()
    {
        Assert.Null(new SessionScreen(Streaming()).Thumbnail);
    }

    [Fact]
    public void The_notice_over_a_session_is_explained_by_its_words_and_button()
    {
        var why = Make.Help("Why", "problem.relayed");
        var session = Streaming();
        session.Notice = Make.Problem("Going through a relay, so it may be slow", why);

        Assert.Equal(new Explanation("Going through a relay, so it may be slow", why), new SessionScreen(session).Notice);
        Assert.Null(new SessionScreen(Streaming()).Notice);
    }

    [Fact]
    public void Only_transfers_the_core_put_words_on_are_listed()
    {
        var session = Streaming();
        session.Transfers.Add(
        [
            new Transfer { Id = 1 },
            new Transfer { Id = 4, Refusal = FileRefusal.NoSpace, Title = "Mac mini is out of space" },
        ]);

        Assert.Equal(["Mac mini is out of space"], new SessionScreen(session).Refusals);
    }

    [Theory]
    [InlineData(InputCapture.Unspecified, false, false)]
    [InlineData(InputCapture.Window, true, false)]
    [InlineData(InputCapture.FullKeyboard, true, true)]
    public void A_window_takes_input_and_grabs_the_keyboard_only_as_the_core_says(InputCapture capture, bool input, bool keyboard)
    {
        var session = Streaming();
        session.Capture = capture;
        var screen = new SessionScreen(session);

        Assert.Equal((input, keyboard), (screen.TakesInput, screen.GrabsKeyboard));
    }

    private static SessionView Streaming() => Make.Session(1, "nMac", phase => phase.Streaming = new Empty());
}
