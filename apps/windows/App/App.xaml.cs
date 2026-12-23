using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.Windows.AppLifecycle;
using OpenRemote.App.Platform;
using OpenRemote.App.Views;
using OpenRemote.Core;
using OpenRemote.Core.Native;
using Openremote.Ui.V1;
using Windows.Graphics;
using Windows.System;
using DispatcherQueue = Microsoft.UI.Dispatching.DispatcherQueue;

namespace OpenRemote.App;

public partial class App : Application
{
    private const string Background = "--background";
    private const string FixtureFlag = "--fixture";

    private readonly AppInstance instance;
    private readonly string[] arguments;
    private readonly Dictionary<ulong, SessionWindow> sessions = [];
    private CoreStore? store;
    private ICoreChannel? core;
    private MainWindow? home;
    private HostWindow? settings;
    private HostWindow? setup;
    private HostWindow? guide;
    private Tray? tray;
    private Notifications? notifications;
    private Window? active;
    private (bool Active, bool Home)? reported;
    private bool asked;
    private string? shownGuide;

    public App(AppInstance instance, string[] arguments)
    {
        this.instance = instance;
        this.arguments = arguments;
        InitializeComponent();
    }

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        var ui = new DispatcherUiThread(DispatcherQueue.GetForCurrentThread());
        var store = new CoreStore(new MrtStringTable());
        this.store = store;
        core = Fixture() is { } path
            ? new FixtureCore(FixtureCore.Load(path), store.Receive)
            : await Task.Run(() => new OpenRemoteCore(new NativeCoreLibrary(), ui, store.Receive));
        notifications = new Notifications(core, ui, ShowHome);
        tray = new Tray(store, core, ShowHome, ShowSettings, Quit);
        store.PropertyChanged += (_, _) => Render();
        store.NoticeArrived += notifications.Show;
        store.UrlRequested += url => _ = Launcher.LaunchUriAsync(new Uri(url));
        store.CursorChanged += cursor => sessions.GetValueOrDefault(cursor.Session)?.ApplyCursor(cursor);
        instance.Activated += (_, _) => ui.Post(ShowHome);
        if (!arguments.Contains(Background))
        {
            ShowHome();
        }
        Render();
    }

    private string? Fixture() => arguments.SkipWhile(argument => argument != FixtureFlag).Skip(1).FirstOrDefault();

    private void Render()
    {
        if (store is null || core is null)
        {
            return;
        }
        var live = store.State.Sessions.Select(session => session.Id).ToHashSet();
        foreach (var (id, window) in sessions.Where(pair => !live.Contains(pair.Key)).ToList())
        {
            sessions.Remove(id);
            window.CloseFromCore();
        }
        foreach (var id in live.Where(id => !sessions.ContainsKey(id)).ToList())
        {
            var window = new SessionWindow(store, core, id);
            sessions[id] = window;
            Track(window);
            window.Closed += (_, _) => sessions.Remove(id);
            window.Activate();
        }
        foreach (var window in sessions.Values)
        {
            window.Render();
        }
        home?.Render();
        settings?.Render();
        setup?.Render();
        RenderGuide(store, core);
        tray?.Render();
        if (store.State.Setup?.AskHosting == true && !asked)
        {
            asked = true;
            ShowSetup();
        }
    }

    private void ShowHome()
    {
        if (store is null || core is null)
        {
            return;
        }
        if (home is null)
        {
            home = new MainWindow(store, core);
            Track(home);
            home.AppWindow.Changed += (_, _) => ReportVisibility();
        }
        home.AppWindow.Show();
        home.Activate();
        ReportVisibility();
    }

    private void ShowSettings()
    {
        if (store is null || core is null)
        {
            return;
        }
        settings ??= Hosted(new SettingsPage(store, core), labels => labels.Label("settings.title"), () => settings = null);
        settings.Activate();
    }

    private void ShowSetup()
    {
        if (store is null || core is null)
        {
            return;
        }
        setup ??= Hosted(new SetupPage(store, core), labels => labels.Label("onboarding.title"), () => setup = null);
        setup.Activate();
    }

    private void RenderGuide(CoreStore store, ICoreChannel core)
    {
        if (store.State.Guide is not { } wanted)
        {
            shownGuide = null;
            guide?.Close();
            return;
        }
        if (shownGuide != wanted.Key)
        {
            shownGuide = wanted.Key;
            guide ??= OpenGuide(store, core);
            guide.Activate();
        }
        guide?.Render();
    }

    private HostWindow OpenGuide(CoreStore store, ICoreChannel core)
    {
        var window = Hosted(new GuidePage(store), _ => "OpenRemote", () => guide = null);
        window.Closed += (_, _) => core.Send(new Intent { CloseGuide = new() });
        window.AppWindow.Resize(new SizeInt32(520, 480));
        return window;
    }

    private HostWindow Hosted(Page page, Func<Labels, string> title, Action closed)
    {
        var window = new HostWindow(store!, title, page);
        Track(window);
        window.Closed += (_, _) => closed();
        if (page is SetupPage setupPage)
        {
            setupPage.Finished += window.Close;
        }
        return window;
    }

    private void Track(Window window)
    {
        window.Activated += (_, change) =>
        {
            if (change.WindowActivationState != WindowActivationState.Deactivated)
            {
                active = window;
            }
            else if (active == window)
            {
                active = null;
            }
            ReportVisibility();
        };
        window.Closed += (_, _) =>
        {
            if (active == window)
            {
                active = null;
            }
            ReportVisibility();
        };
    }

    private void ReportVisibility()
    {
        var now = (active is not null, home?.IsShown ?? false);
        if (reported == now)
        {
            return;
        }
        reported = now;
        core?.Send(Intents.Visibility(now.Item1, now.Item2));
    }

    private void Quit()
    {
        foreach (var window in sessions.Values.ToList())
        {
            window.CloseFromCore();
        }
        tray?.Dispose();
        notifications?.Dispose();
        (core as IDisposable)?.Dispose();
        Exit();
    }
}
