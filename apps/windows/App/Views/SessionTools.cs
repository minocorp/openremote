using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;
using Windows.Storage.Pickers;
using WinRT.Interop;
using Visibility = Microsoft.UI.Xaml.Visibility;

namespace OpenRemote.App.Views;

internal sealed class SessionTools
{
    private const string DisplayGroup = "displays";
    private readonly ICoreChannel core;
    private readonly ulong id;
    private readonly nint window;
    private readonly DropDownButton display = new();
    private readonly TextBlock displayNumber = new() { VerticalAlignment = VerticalAlignment.Center };
    private readonly MenuFlyout displays = new();
    private readonly Border viewOnly = new() { Padding = new Thickness(8, 4, 8, 4), Child = new FontIcon { Glyph = "\uE7B3" } };
    private readonly DropDownButton keyboard = new() { Content = new FontIcon { Glyph = "\uE765" } };
    private readonly ToggleMenuFlyoutItem fullKeyboard = new();
    private readonly ToggleMenuFlyoutItem swap = new();
    private readonly ToggleMenuFlyoutItem capsLock = new();
    private readonly MenuFlyoutSeparator beforeCtrlAltDel = new();
    private readonly MenuFlyoutItem ctrlAltDel = new();
    private readonly DropDownButton files = new();
    private readonly InfoBadge badge = new() { Visibility = Visibility.Collapsed };
    private readonly TextBlock filesHeader = new() { Style = Style("BodyStrongTextBlockStyle") };
    private readonly StackPanel incoming = new() { Spacing = 4 };
    private readonly Button receiveAll = new();
    private readonly Button send = new();
    private readonly TextBlock transfer = new() { TextWrapping = TextWrapping.Wrap };
    private readonly ProgressBar progress = new() { Maximum = 1 };
    private readonly StackPanel refusals = new() { Spacing = 2 };
    private readonly Button connection = new() { Content = new FontIcon { Glyph = "\uE701" } };
    private readonly Flyout connectionFlyout = new();
    private readonly Grid stats = new() { ColumnSpacing = 12, RowSpacing = 4 };
    private readonly ProblemPanel notice = new();
    private readonly Button disconnect = new() { Content = new FontIcon { Glyph = "\uE711" } };
    private SessionScreen? screen;

    public SessionTools(ICoreChannel core, ulong id, nint window, Action close)
    {
        this.core = core;
        this.id = id;
        this.window = window;
        display.Content = Row(new FontIcon { Glyph = "\uE7F4" }, displayNumber);
        display.Flyout = displays;
        fullKeyboard.Click += (_, _) => core.Send(Intents.FullKeyboard(id, fullKeyboard.IsChecked));
        swap.Click += (_, _) => Prefs(Intents.SwapCommandControl, swap.IsChecked);
        capsLock.Click += (_, _) => Prefs(Intents.CapsLockSwitchesInput, capsLock.IsChecked);
        ctrlAltDel.Click += (_, _) => core.Send(new Intent { SendCtrlAltDel = id });
        var keyboardMenu = new MenuFlyout();
        keyboardMenu.Items.Add(fullKeyboard);
        keyboardMenu.Items.Add(swap);
        keyboardMenu.Items.Add(capsLock);
        keyboardMenu.Items.Add(beforeCtrlAltDel);
        keyboardMenu.Items.Add(ctrlAltDel);
        keyboard.Flyout = keyboardMenu;
        files.Content = Row(new FontIcon { Glyph = "\uE8B7" }, badge);
        receiveAll.Click += async (_, _) => await ReceiveAll();
        send.Click += async (_, _) => await PickAndSend();
        var filesPanel = new StackPanel { Spacing = 8, MinWidth = 260 };
        filesPanel.Children.Add(filesHeader);
        filesPanel.Children.Add(incoming);
        filesPanel.Children.Add(receiveAll);
        filesPanel.Children.Add(new Border { Height = 1, Background = Brush("DividerStrokeColorDefaultBrush") });
        filesPanel.Children.Add(send);
        filesPanel.Children.Add(transfer);
        filesPanel.Children.Add(progress);
        filesPanel.Children.Add(refusals);
        files.Flyout = new Flyout { Content = filesPanel };
        stats.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        stats.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var connectionPanel = new StackPanel { Spacing = 12 };
        connectionPanel.Children.Add(stats);
        connectionPanel.Children.Add(notice);
        connectionFlyout.Content = connectionPanel;
        connection.Flyout = connectionFlyout;
        notice.Requested += core.Send;
        notice.Done += connectionFlyout.Hide;
        disconnect.Click += (_, _) => close();
    }

    public IEnumerable<UIElement> Buttons(bool fullScreen)
    {
        yield return display;
        yield return viewOnly;
        yield return keyboard;
        yield return files;
        yield return connection;
        if (fullScreen)
        {
            yield return disconnect;
        }
    }

    public void Render(SessionScreen next, Labels labels)
    {
        screen = next;
        var session = next.View;
        var tools = session.Tools ?? new SessionToolbar();
        display.Visibility = Shown(tools.Display.Length > 0);
        Label(display, tools.Display);
        displayNumber.Text = tools.DisplayNumber.ToString(CultureInfo.InvariantCulture);
        displayNumber.Visibility = Shown(tools.DisplayNumber != 0);
        displays.Items.Clear();
        foreach (var choice in session.Displays)
        {
            var item = new RadioMenuFlyoutItem { Text = choice.Name, GroupName = DisplayGroup, IsChecked = choice.Id == session.ActiveDisplay };
            item.Click += (_, _) => core.Send(new Intent { SwitchDisplay = new SwitchDisplay { Session = id, Display = choice.Id } });
            displays.Items.Add(item);
        }
        viewOnly.Visibility = Shown(tools.ViewOnly);
        Label(viewOnly, labels.Label("session.tools.view_only"));
        keyboard.Visibility = Shown(tools.Keyboard);
        Label(keyboard, labels.Label("session.tools.keyboard"));
        fullKeyboard.Text = labels.Label("session.tools.full_keyboard");
        fullKeyboard.IsChecked = session.FullKeyboard;
        swap.Text = labels.Label("keyboard.swap_command_control");
        swap.IsChecked = session.Keyboard?.SwapCommandControl ?? false;
        capsLock.Text = labels.Label("keyboard.caps_lock_switches_input");
        capsLock.IsChecked = session.Keyboard?.CapsLockSwitchesInput ?? false;
        ctrlAltDel.Text = labels.Label("keyboard.send_ctrl_alt_del");
        ctrlAltDel.Visibility = Shown(session.CtrlAltDel);
        beforeCtrlAltDel.Visibility = Shown(session.CtrlAltDel);
        files.Visibility = Shown(tools.Files.Length > 0);
        Label(files, tools.Files);
        badge.Value = (int)tools.FilesBadge;
        badge.Visibility = Shown(tools.FilesBadge != 0);
        filesHeader.Text = labels.Label("session.files.header");
        incoming.Children.Clear();
        foreach (var file in session.Incoming)
        {
            incoming.Children.Add(Row(new TextBlock { Text = file.Name }, new TextBlock { Text = file.Size, Foreground = Brush("TextFillColorSecondaryBrush") }));
        }
        receiveAll.Content = labels.Label("session.files.receive_all");
        receiveAll.Visibility = Shown(session.Incoming.Count > 0);
        send.Content = labels.Label("session.files.send");
        RenderTransfers(session.FilesProgress, next.Refusals);
        Label(connection, labels.Label("session.tools.connection"));
        RenderConnection(session.Connection);
        notice.Show(next.Notice, labels);
        notice.Visibility = Shown(next.Notice is not null);
        Label(disconnect, labels.Label("session.tools.disconnect"));
    }

    public void SendFiles(IEnumerable<string> paths)
    {
        var intent = new SendFiles { Session = id };
        intent.Paths.AddRange(paths);
        if (intent.Paths.Count > 0)
        {
            core.Send(new Intent { SendFiles = intent });
        }
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private static Style Style(string key) => (Style)Application.Current.Resources[key];

    private static Brush Brush(string key) => (Brush)Application.Current.Resources[key];

    private static StackPanel Row(UIElement first, UIElement second)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        row.Children.Add(first);
        row.Children.Add(second);
        return row;
    }

    private static void Label(FrameworkElement element, string text)
    {
        AutomationProperties.SetName(element, text);
        ToolTipService.SetToolTip(element, text);
    }

    private void RenderTransfers(FilesProgress? moving, IReadOnlyList<string> refused)
    {
        transfer.Text = moving?.Title ?? "";
        transfer.Visibility = Shown(moving is not null);
        progress.Value = moving is null ? 0 : (double)moving.DoneBytes / Math.Max(moving.TotalBytes, 1);
        progress.Visibility = Shown(moving is not null);
        refusals.Children.Clear();
        foreach (var refusal in refused)
        {
            refusals.Children.Add(new TextBlock { Text = refusal, TextWrapping = TextWrapping.Wrap, Foreground = Brush("SystemFillColorCriticalBrush") });
        }
    }

    private void RenderConnection(IReadOnlyList<StatRow> rows)
    {
        stats.Children.Clear();
        stats.RowDefinitions.Clear();
        foreach (var (index, row) in rows.Index())
        {
            stats.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var name = new TextBlock { Text = row.Label, Foreground = Brush("TextFillColorSecondaryBrush") };
            var value = new StackPanel();
            value.Children.Add(new TextBlock { Text = row.Value });
            if (row.Detail.Length > 0)
            {
                value.Children.Add(new TextBlock { Text = row.Detail, Style = Style("CaptionTextBlockStyle"), Foreground = Brush("TextFillColorSecondaryBrush") });
            }
            Grid.SetRow(name, index);
            Grid.SetRow(value, index);
            Grid.SetColumn(value, 1);
            stats.Children.Add(name);
            stats.Children.Add(value);
        }
    }

    private void Prefs(Func<string, KeyboardPrefs?, bool, Intent> change, bool on)
    {
        if (screen is { } current)
        {
            core.Send(change(current.View.Machine, current.View.Keyboard, on));
        }
    }

    private async Task PickAndSend()
    {
        var picker = new FileOpenPicker();
        InitializeWithWindow.Initialize(picker, window);
        picker.FileTypeFilter.Add("*");
        var picked = await picker.PickMultipleFilesAsync();
        SendFiles(picked.Select(file => file.Path));
    }

    private async Task ReceiveAll()
    {
        var picker = new FolderPicker();
        InitializeWithWindow.Initialize(picker, window);
        picker.FileTypeFilter.Add("*");
        if (await picker.PickSingleFolderAsync() is { } folder)
        {
            core.Send(new Intent { ReceiveFiles = new ReceiveFiles { Session = id, Folder = folder.Path } });
        }
    }
}
