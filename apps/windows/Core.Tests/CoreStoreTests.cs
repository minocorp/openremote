using System.ComponentModel;
using OpenRemote.Core.Screens;
using OpenRemote.Core.Tests.Support;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests;

public sealed class CoreStoreTests
{
    [Fact]
    public void A_new_store_draws_no_home_until_the_core_names_a_layout()
    {
        var store = new CoreStore(new NoStrings());

        Assert.Equal(HomeLayout.Unspecified, store.Home.Layout);
        Assert.Empty(store.Sessions);
        Assert.Empty(store.Approvals);
        Assert.Equal("", store.Labels.Language);
    }

    [Fact]
    public void A_snapshot_replaces_every_view_and_announces_it()
    {
        var store = new CoreStore(new NoStrings());
        var changes = new List<string?>();
        ((INotifyPropertyChanged)store).PropertyChanged += (_, change) => changes.Add(change.PropertyName);
        var state = new AppState
        {
            Language = "ko",
            Home = HomeLayout.Grid,
            Machines = { Make.Machine("nMac", "Mac mini") },
            Sessions = { Make.Session(7, "nMac", phase => phase.Streaming = new()) },
        };
        state.Sessions[0].Title = "Mac mini";

        store.Receive(new FromCore { State = state });

        Assert.Same(state, store.State);
        Assert.Equal(HomeLayout.Grid, store.Home.Layout);
        Assert.Equal("Mac mini", store.Sessions.Single().View.Title);
        Assert.Equal("ko", store.Labels.Language);
        Assert.Equal([string.Empty], changes);
    }

    [Fact]
    public void Notices_links_and_cursors_are_passed_on_as_they_came()
    {
        var store = new CoreStore(new NoStrings());
        var notices = new List<Notice>();
        var urls = new List<string>();
        var cursors = new List<CursorUpdate>();
        store.NoticeArrived += notices.Add;
        store.UrlRequested += urls.Add;
        store.CursorChanged += cursors.Add;
        var online = new Notice { Title = "Mac mini is on", MachineOnline = new Notice.Types.MachineOnline { Machine = "nMac" } };
        var cursor = new CursorUpdate { Session = 1, Moved = new SurfacePoint { X = 3, Y = 4 } };

        store.Receive(new FromCore { Notice = online });
        store.Receive(new FromCore { OpenUrl = "https://example.com/help" });
        store.Receive(new FromCore { Cursor = cursor });

        Assert.Equal([online], notices);
        Assert.Equal(["https://example.com/help"], urls);
        Assert.Equal([cursor], cursors);
    }
}
