using OpenRemote.Core.Screens;
using OpenRemote.Core.Tests.Support;
using Openremote.Ui.V1;
using Openremote.Wire.V1;
using Phase = Openremote.Ui.V1.SessionPhase.PhaseOneofCase;

namespace OpenRemote.Core.Tests;

public sealed class FixtureTests
{
    public static TheoryData<string, string> Fixtures =>
        [.. Repo.Languages.SelectMany(language => Repo.Fixtures(language).Select(name => (language, name)))];

    public static TheoryData<string> Languages => [.. Repo.Languages];

    [Fact]
    public void Every_design_state_is_generated_in_both_languages()
    {
        Assert.True(Repo.Fixtures("en").Count >= 60);
        Assert.Equal(Repo.Fixtures("en"), Repo.Fixtures("ko"));
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_fixture_loads_with_thumbnails_that_exist(string language, string name)
    {
        var state = FixtureCore.Load(Repo.Fixture(language, name));

        Assert.All(
            state.Machines.Select(machine => machine.ThumbnailPath).Concat(state.Sessions.Select(session => session.ThumbnailPath)).Where(path => path.Length > 0),
            path => Assert.True(File.Exists(path), path));
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_fixture_speaks_the_language_of_its_folder_and_the_labels_follow(string language, string name)
    {
        var store = Store(language, name);

        Assert.Equal(language, store.State.Language);
        Assert.Equal(language, store.Labels.Language);
        Assert.Equal(Repo.Strings.Find(language, "home.title"), store.Labels.Label("home.title"));
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_word_the_windows_shell_draws_is_written_by_the_core(string language, string name)
    {
        var state = Store(language, name).State;

        Assert.All(state.Machines, Card);
        Assert.All(state.HiddenMachines, hidden => Assert.All(new[] { hidden.Title, hidden.Reason }, Assert.NotEmpty));
        Assert.All(state.Sessions, Session);
        Assert.All(state.Setup?.Steps ?? [], step => Assert.All(new[] { step.Title, step.Sentence }, Assert.NotEmpty));
        Assert.All(state.Setup?.Steps ?? [], step => Assert.Equal(step.Action is not null, step.Button.Length > 0));
        Assert.All(Problems(state), Explained);
        Assert.All(state.Machines.Select(Ending.Of).OfType<Ending>(), ending => Explained(ending.Explanation));
        Assert.Equal(state.Host is not null, state.Hosting is { Activity.Length: > 0 });
        Assert.Equal(state.Host?.ApprovalRequests.Count ?? 0, state.Hosting?.Approvals.Count ?? 0);
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void The_views_pass_the_words_of_the_core_through_unchanged(string language, string name)
    {
        var store = Store(language, name);
        var state = store.State;

        Assert.Equal(state.Problem?.Title, store.Home.Problem?.Title);
        Assert.Equal(state.Problem?.Remedy, store.Home.Problem?.Remedy);
        Assert.Equal(
            state.Machines.Select(machine => (machine.Ending?.Cause?.Title, machine.Ending?.Cause?.Remedy)),
            state.Machines.Select(Ending.Of).Select(ending => (ending?.Explanation.Title, ending?.Explanation.Remedy)));
        Assert.Equal(state.Sessions, store.Sessions.Select(screen => screen.View));
        Assert.Equal(
            state.Sessions.Select(session => state.Machines.Single(machine => machine.Id == session.Machine).Name),
            store.Sessions.Select(screen => screen.View.Title));
        Assert.Equal(
            state.Hosting?.Approvals.Select(approval => (approval.Title, approval.Code)) ?? [],
            store.Approvals.Select(approval => (approval.Title, approval.Code)));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_presence_fixture_shows_the_device_for_mine_the_initial_for_others_and_rings_for_control(string language)
    {
        var faces = Store(language, "home-presence").State.Machines.Select(machine => machine.Card.Presence);

        Assert.Equal(
            [
                (CardPresence.FaceOneofCase.Device, "", false),
                (CardPresence.FaceOneofCase.Device, "", true),
                (CardPresence.FaceOneofCase.Initial, "민", false),
                (CardPresence.FaceOneofCase.Initial, "민", true),
            ],
            faces.Select(face => (face.FaceCase, face.Initial, face.Ring)));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_approval_fixture_blurs_the_last_screen_behind_a_grouped_code(string language)
    {
        var stage = Store(language, "session-awaiting-approval").Sessions.Single().View.Stage;

        Assert.Equal(StageBackdrop.Blurred, stage.Backdrop);
        Assert.Matches("^[0-9]{3} [0-9]{3}$", stage.Code.Grouped);
        Assert.NotEmpty(stage.Code.Spoken);
        Assert.NotEmpty(stage.Text);
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_host_key_fixture_offers_the_pinned_identity_and_forgetting_it(string language)
    {
        var problem = Explanation.Of(Store(language, "problem-host-key-changed").State.Machines.Single().Problem);

        Assert.Equal(Remedy.ActionOneofCase.HostKey, problem?.Remedy?.ActionCase);
        Assert.Equal(new Intent { ForgetHostKey = "nMacMiniCNTRL" }, problem?.Remedy?.HostKey.Forget);
        Assert.NotEmpty(problem?.Remedy?.HostKey.Pinned ?? "");
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_settings_fixture_pairs_the_waiting_request_with_its_decisions(string language)
    {
        var store = Store(language, "settings-approval-request");
        var request = store.State.Host.ApprovalRequests.Single();
        var approval = store.Approvals.Single();

        Assert.Equal("482 913", approval.Code.Grouped);
        Assert.Equal(store.State.Hosting.Approvals.Single().Title, approval.Title);
        Assert.Equal(Intents.Decide(request.KeySha256, true), approval.Approve);
        Assert.Equal(Intents.Decide(request.KeySha256, false), approval.Deny);
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void A_session_taken_over_closes_its_window_and_leaves_its_words_and_the_way_back_on_the_card(string language)
    {
        var store = Store(language, "session-ended-taken-over");
        var ending = Ending.Of(store.State.Machines.Single());

        Assert.Empty(store.Sessions);
        Assert.NotEmpty(ending?.Explanation.Title ?? "");
        Assert.Equal(new Intent { Connect = "nMacMiniCNTRL" }, ending?.Explanation.Remedy?.Send);
        Assert.Equal(new Intent { DismissSession = 7 }, ending?.Dismiss);
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_card_ending_dismisses_a_session_that_no_longer_has_a_window(string language, string name)
    {
        var state = Store(language, name).State;
        var windows = state.Sessions.Select(session => session.Id).ToHashSet();

        Assert.All(
            state.Machines.Select(Ending.Of).OfType<Ending>(),
            ending => Assert.DoesNotContain(ending.Dismiss.DismissSession, windows));
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_window_closes_through_its_own_session(string language, string name)
    {
        Assert.All(
            Store(language, name).State.Sessions,
            session => Assert.Contains(session.Close, new[] { new Intent { CancelConnect = session.Id }, new Intent { Disconnect = session.Id } }));
    }

    [Theory]
    [InlineData("session-starting", Intent.IntentOneofCase.CancelConnect, false, false)]
    [InlineData("session-awaiting-approval", Intent.IntentOneofCase.CancelConnect, false, false)]
    [InlineData("session-awaiting-take-over", Intent.IntentOneofCase.CancelConnect, false, false)]
    [InlineData("session-streaming", Intent.IntentOneofCase.Disconnect, true, false)]
    [InlineData("session-full-keyboard", Intent.IntentOneofCase.Disconnect, true, true)]
    [InlineData("session-streaming-view-only", Intent.IntentOneofCase.Disconnect, false, false)]
    [InlineData("session-reconnecting", Intent.IntentOneofCase.Disconnect, false, false)]
    public void Each_session_fixture_says_how_to_close_it_and_what_input_to_take(string name, Intent.IntentOneofCase close, bool input, bool keyboard)
    {
        Assert.All(Repo.Languages, language =>
        {
            var screen = Store(language, name).Sessions.Single();
            Assert.Equal((close, input, keyboard), (screen.View.Close.IntentCase, screen.TakesInput, screen.GrabsKeyboard));
        });
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_unreachable_fixture_explains_each_hidden_machine_with_its_own_button(string language)
    {
        var hidden = Store(language, "home-unreachable").State.HiddenMachines;

        Assert.Equal(
            [new Intent { CopyGrant = "nMeetingRoomCNTRL" }, new Intent { OpenHelp = "problem.not_allowed.other_owner" }],
            hidden.Select(machine => Explanation.Of(machine).Remedy?.Send));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void The_files_fixture_lists_what_to_receive_one_bar_and_the_refusal(string language)
    {
        var screen = Store(language, "session-files").Sessions.Single();
        var session = screen.View;

        Assert.Equal(3u, session.Tools.FilesBadge);
        Assert.NotEmpty(session.Tools.Files);
        Assert.Equal(3, session.Incoming.Count);
        Assert.NotEmpty(session.FilesProgress.Title);
        Assert.Equal(0.4, (double)session.FilesProgress.DoneBytes / session.FilesProgress.TotalBytes, 3);
        Assert.Equal([session.Transfers[2].Title], screen.Refusals);
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void A_view_only_session_shows_the_eye_and_no_keyboard_or_files(string language)
    {
        var tools = Store(language, "session-streaming-view-only").Sessions.Single().View.Tools;

        Assert.Equal((true, false, ""), (tools.ViewOnly, tools.Keyboard, tools.Files));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void Controlling_a_windows_host_offers_ctrl_alt_del(string language)
    {
        var session = Store(language, "session-full-keyboard").Sessions.Single().View;

        Assert.True(session.CtrlAltDel);
        Assert.True(session.Tools.Keyboard);
    }

    [Theory]
    [InlineData("home-many", HomeLayout.Grid)]
    [InlineData("home-empty", HomeLayout.Empty)]
    [InlineData("home-unreachable", HomeLayout.Empty)]
    [InlineData("problem-tailscale-stopped", HomeLayout.Problem)]
    [InlineData("problem-host-not-manageable", HomeLayout.Problem)]
    public void Each_home_fixture_opens_on_the_layout_the_core_chose(string name, HomeLayout layout)
    {
        Assert.All(Repo.Languages, language => Assert.Equal(layout, Store(language, name).Home.Layout));
    }

    [Theory]
    [MemberData(nameof(Fixtures))]
    public void Every_fixture_names_its_home_layout_and_brings_setup_steps_only_while_hosting_is_on(string language, string name)
    {
        var state = Store(language, name).State;

        Assert.NotEqual(HomeLayout.Unspecified, state.Home);
        Assert.True(state.Host?.Enabled == true || (state.Setup?.Steps.Count ?? 0) == 0);
    }

    [Theory]
    [InlineData("host-idle", HostIndicator.Idle)]
    [InlineData("host-session", HostIndicator.Connected)]
    [InlineData("host-session-view", HostIndicator.Connected)]
    public void The_host_fixtures_light_the_tray_only_while_a_device_is_connected(string name, HostIndicator indicator)
    {
        Assert.All(Repo.Languages, language =>
        {
            var state = Store(language, name).State;
            Assert.Equal(indicator, state.Hosting.Indicator);
            Assert.Null(state.Host.Current);
        });
    }

    [Fact]
    public void The_onboarding_fixture_asks_the_hosting_question()
    {
        Assert.True(Store("en", "onboarding-ask").State.Setup.AskHosting);
    }

    [Fact]
    public void The_fixture_core_hands_over_its_state_and_keeps_what_the_views_send()
    {
        FromCore? received = null;
        var state = FixtureCore.Load(Repo.Fixture("en", "home-single"));
        var core = new FixtureCore(state, message => received = message);
        var input = Inputs.Key(0x1E, true, false);

        core.Send(new Intent { Connect = "nMac" });
        core.Input(3, input);

        Assert.Equal(state, received?.State);
        Assert.Equal([new Intent { Connect = "nMac" }], core.Sent);
        Assert.Equal([(3UL, input)], core.Inputs);
        Assert.Equal(SurfaceStatus.NoCore, core.Attach(3, 1, new SurfaceSize(1, 1, 1000)));
    }

    private static CoreStore Store(string language, string name)
    {
        var store = new CoreStore(Repo.Strings);
        _ = new FixtureCore(FixtureCore.Load(Repo.Fixture(language, name)), store.Receive);
        return store;
    }

    private static IEnumerable<Problem> Problems(AppState state) =>
        new[] { state.Problem, state.Pairing?.Problem }
            .Concat(state.Machines.Select(machine => machine.Problem))
            .Concat(state.Sessions.Select(session => session.Notice))
            .OfType<Problem>();

    private static void Explained(Problem problem) => Explained(Explanation.Of(problem)!);

    private static void Explained(Explanation explanation)
    {
        Assert.NotEmpty(explanation.Title);
        Assert.NotEmpty(explanation.Remedy?.Text ?? "-");
    }

    private static void Card(Machine machine)
    {
        Assert.NotNull(machine.Card);
        Assert.All(new[] { machine.Card.Status, machine.Card.Label, machine.Card.Tooltip }, Assert.NotEmpty);
        Assert.True(machine.Problem is not null || machine.Card.MarkCase is CardFace.MarkOneofCase.None or CardFace.MarkOneofCase.Presence);
    }

    private static void Session(SessionView session)
    {
        Assert.NotEmpty(session.ScreenLabel);
        Assert.NotNull(session.Stage);
        Assert.NotNull(session.Tools);
        Assert.NotEmpty(session.Stage.Text);
        Assert.Equal(session.Phase?.PhaseCase == Phase.AwaitingApproval, session.Stage.Code is not null);
        Assert.All(session.Connection, row => Assert.All(new[] { row.Label, row.Value }, Assert.NotEmpty));
        Assert.All(session.Transfers.Where(transfer => transfer.Refusal != FileRefusal.Unspecified), transfer => Assert.NotEmpty(transfer.Title));
        Assert.True(session.FilesProgress is null or { Title.Length: > 0, TotalBytes: > 0 });
        Assert.NotEmpty(session.Title);
    }
}
