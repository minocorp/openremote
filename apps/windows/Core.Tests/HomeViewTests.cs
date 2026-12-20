using Google.Protobuf.WellKnownTypes;
using OpenRemote.Core.Screens;
using OpenRemote.Core.Tests.Support;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests;

public sealed class HomeViewTests
{
    private static readonly Remedy OpenTailscale = Make.Help("Open Tailscale", "problem.tailscale_stopped");

    [Fact]
    public void The_whole_screen_problem_is_explained_by_the_words_and_button_the_core_wrote()
    {
        var problem = Make.Problem("Tailscale is turned off", OpenTailscale);
        var stopped = new AppState { Home = HomeLayout.Problem, Problem = problem, Machines = { Make.Machine("nMac", "Mac mini") } };

        Assert.Equal(new HomeView(HomeLayout.Problem, new Explanation("Tailscale is turned off", OpenTailscale)), HomeView.Of(stopped));
    }

    [Fact]
    public void The_layout_is_the_one_the_core_chose_whatever_else_the_state_holds()
    {
        var cards = new AppState { Home = HomeLayout.Empty, Machines = { Make.Machine("nMac", "Mac mini") } };

        Assert.Equal(HomeLayout.Empty, HomeView.Of(cards).Layout);
        Assert.Equal(HomeLayout.Grid, HomeView.Of(new AppState { Home = HomeLayout.Grid }).Layout);
    }

    [Fact]
    public void A_state_without_a_layout_draws_no_home_and_explains_nothing()
    {
        Assert.Null(Explanation.Of((Problem?)null));
        Assert.Equal(new HomeView(HomeLayout.Unspecified, null), HomeView.Of(new AppState()));
    }

    [Fact]
    public void A_problem_is_explained_by_the_words_and_button_the_core_wrote()
    {
        var problem = Make.Problem("Mac mini is off or asleep", Make.Close("Close"));

        Assert.Equal(new Explanation("Mac mini is off or asleep", Make.Close("Close")), Explanation.Of(problem));
    }

    [Fact]
    public void A_hidden_machine_is_explained_by_its_reason_and_remedy()
    {
        var copy = new Remedy { Text = "Copy Policy", Send = new Intent { CopyGrant = "nNas" } };
        var hidden = new HiddenMachine { Id = "nNas", Name = "NAS", Title = "NAS needs one line in your Tailscale policy", Reason = "Needs policy", Remedy = copy };

        Assert.Equal(new Explanation("NAS needs one line in your Tailscale policy", copy), Explanation.Of(hidden));
    }

    [Fact]
    public void A_card_whose_session_ended_with_words_carries_them_and_the_way_to_dismiss_it()
    {
        var again = new Remedy { Text = "View Here Again", Send = new Intent { Connect = "nMac" } };
        var machine = Make.Ended("nMac", "Mac mini", new EndCause { Title = "Now viewing on iPad", Remedy = again }, session: 4);

        Assert.Equal(
            new Ending(new Explanation("Now viewing on iPad", again), new Intent { DismissSession = 4 }),
            Ending.Of(machine));
    }

    [Fact]
    public void A_card_without_an_ending_has_nothing_to_call_out()
    {
        Assert.Null(Ending.Of(Make.Machine("nMac", "Mac mini")));
    }

    [Fact]
    public void An_ending_offers_the_button_the_core_put_on_it()
    {
        var reconnect = new Remedy { Text = "Reconnect", Send = new Intent { Connect = "nMac" } };
        var cause = new EndCause { Title = "Lost the connection to Mac mini", Remedy = reconnect };

        Assert.Equal(new Explanation("Lost the connection to Mac mini", reconnect), Explanation.Of(cause));
    }
}
