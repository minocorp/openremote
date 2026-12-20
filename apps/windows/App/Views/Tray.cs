using Google.Protobuf.WellKnownTypes;
using H.NotifyIcon;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using OpenRemote.App.Platform;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;
using Visibility = Microsoft.UI.Xaml.Visibility;
using Path = System.IO.Path;

namespace OpenRemote.App.Views;

internal sealed class Tray : IDisposable
{
    private const string Name = "OpenRemote";
    private static readonly Uri IconFile = new(Path.Combine(AppContext.BaseDirectory, "generated", "OpenRemote.ico"));
    private readonly CoreStore store;
    private readonly ICoreChannel core;
    private readonly TaskbarIcon icon;
    private readonly MenuFlyout menu = new();
    private readonly MenuFlyoutItem activity = new() { IsEnabled = false };
    private readonly ToggleMenuFlyoutItem hosting = new();
    private readonly MenuFlyoutItem end = new();
    private readonly MenuFlyoutItem open = new();
    private readonly MenuFlyoutItem settings = new();
    private readonly MenuFlyoutItem quit = new();
    private readonly ImageSource idleIcon = new BitmapImage(IconFile);
    private readonly ImageSource connectedIcon = ConnectedIcon();
    private (IReadOnlyList<ApprovalView> Approvals, string Language) shown = ([], "");
    private List<MenuFlyoutItemBase> approvals = [];

    public Tray(CoreStore store, ICoreChannel core, Action open, Action settings, Action quit)
    {
        this.store = store;
        this.core = core;
        hosting.Click += (_, _) => core.Send(new Intent { SetHostEnabled = hosting.IsChecked });
        end.Click += (_, _) => core.Send(new Intent { EndRemoteSession = new Empty() });
        this.open.Click += (_, _) => open();
        this.settings.Click += (_, _) => settings();
        this.quit.Click += (_, _) => quit();
        menu.Items.Add(activity);
        menu.Items.Add(hosting);
        menu.Items.Add(end);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(this.open);
        menu.Items.Add(this.settings);
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(this.quit);
        icon = new TaskbarIcon
        {
            ToolTipText = Name,
            IconSource = idleIcon,
            ContextMenuMode = ContextMenuMode.SecondWindow,
            NoLeftClickDelay = true,
            LeftClickCommand = new Command(open),
            ContextFlyout = menu,
        };
        icon.ForceCreate();
        Render();
    }

    public void Render()
    {
        var state = store.State;
        var labels = store.Labels;
        var connected = state.Hosting?.Indicator == HostIndicator.Connected;
        activity.Text = state.Hosting?.Activity ?? "";
        activity.Visibility = Shown(state.Hosting is not null);
        hosting.Text = labels.Label("settings.allow_remote_access");
        hosting.IsChecked = state.Host?.Enabled ?? false;
        hosting.Visibility = Shown(state.Host is not null);
        end.Text = labels.Label("host.end");
        end.Visibility = Shown(connected);
        open.Text = labels.Label("host.open");
        settings.Text = labels.Label("host.settings");
        quit.Text = labels.Label("host.quit");
        ShowApprovals(store.Approvals, labels);
        icon.IconSource = connected ? connectedIcon : idleIcon;
        icon.ToolTipText = connected ? state.Hosting?.Activity ?? Name : Name;
    }

    public void Dispose() => icon.Dispose();

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private static GeneratedIconSource ConnectedIcon() =>
        new()
        {
            BackgroundSource = new BitmapImage(IconFile),
            Text = "\u25CF",
            FontSize = 64,
            TextMargin = new Thickness(64, 56, 0, 0),
            Foreground = new SolidColorBrush((Windows.UI.Color)Application.Current.Resources["SystemAccentColor"]),
        };

    private void ShowApprovals(IReadOnlyList<ApprovalView> current, Labels labels)
    {
        if (current.SequenceEqual(shown.Approvals) && labels.Language == shown.Language)
        {
            return;
        }
        shown = (current, labels.Language);
        foreach (var item in approvals)
        {
            menu.Items.Remove(item);
        }
        approvals = [.. current.Select(approval => Approval(approval, labels))];
        var at = menu.Items.IndexOf(activity) + 1;
        foreach (var (offset, item) in approvals.Index())
        {
            menu.Items.Insert(at + offset, item);
        }
    }

    private MenuFlyoutSubItem Approval(ApprovalView approval, Labels labels)
    {
        var item = new MenuFlyoutSubItem { Text = approval.Title };
        var code = new MenuFlyoutItem { Text = approval.Code.Grouped, IsEnabled = false };
        AutomationProperties.SetName(code, approval.Code.Spoken);
        item.Items.Add(code);
        item.Items.Add(Send(labels.Label("approval.approve"), approval.Approve));
        item.Items.Add(Send(labels.Label("approval.deny"), approval.Deny));
        return item;
    }

    private MenuFlyoutItem Send(string text, Intent intent)
    {
        var item = new MenuFlyoutItem { Text = text };
        item.Click += (_, _) => core.Send(intent);
        return item;
    }
}
