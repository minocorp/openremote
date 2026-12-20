using System.Reflection;
using Google.Protobuf.WellKnownTypes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ipc.V1;
using Openremote.Ui.V1;
using QRCoder;
using Windows.Storage.Streams;
using Visibility = Microsoft.UI.Xaml.Visibility;

namespace OpenRemote.App.Views;

public sealed partial class SettingsPage : Page, IRendered
{
    private const int QrPixelsPerModule = 8;
    private readonly CoreStore store;
    private readonly ICoreChannel core;
    private string? pairing;

    public SettingsPage(CoreStore store, ICoreChannel core)
    {
        this.store = store;
        this.core = core;
        InitializeComponent();
        Version.Text = Assembly.GetEntryAssembly()?.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "";
        Render();
    }

    public void Render()
    {
        var state = store.State;
        var host = state.Host;
        var viewer = state.Settings ?? new Settings();
        var labels = store.Labels;
        ShowLabels(labels);
        Requests.Children.Clear();
        foreach (var approval in store.Approvals)
        {
            Requests.Children.Add(ApprovalCard(approval, labels));
        }
        HostSection.Visibility = host is not null ? Visibility.Visible : Visibility.Collapsed;
        Hosting.IsOn = host?.Enabled ?? false;
        Readiness.Text = state.Hosting?.Readiness ?? "";
        Permissions.Children.Clear();
        foreach (var step in (IEnumerable<SetupItem>?)state.Setup?.Steps ?? [])
        {
            Permissions.Children.Add(StepRows.Build(step, labels, core));
        }
        RequireBiometric.IsOn = host?.Settings?.RequireBiometric ?? false;
        LockOnEnd.IsOn = host?.Settings?.LockOnEnd ?? false;
        Approved.Children.Clear();
        foreach (var device in (IEnumerable<ApprovedDevice>?)host?.ApprovedDevices ?? [])
        {
            Approved.Children.Add(ApprovedRow(device, labels));
        }
        var url = host?.PairingUrl ?? "";
        AddDevice.Visibility = url.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        if (url != pairing)
        {
            pairing = url;
            _ = ShowPairing(url);
        }
        SaveLastScreen.IsOn = viewer.SaveLastScreen;
        DataSaver.IsOn = viewer.DataSaver;
    }

    private static Style NamedStyle(string key) => (Style)Application.Current.Resources[key];

    private void ShowLabels(Labels labels)
    {
        Hosting.Header = labels.Label("settings.allow_remote_access");
        PermissionsHeading.Text = labels.Label("settings.permissions");
        VerifyHeading.Text = labels.Label("settings.verify");
        RequireBiometric.Header = labels.Label("settings.require_biometric");
        LockOnEnd.Header = labels.Label("settings.lock_on_end");
        ApprovedHeading.Text = labels.Label("settings.approved_devices");
        AddDevice.Content = labels.Label("settings.add_device");
        PairingHeading.Text = labels.Label("settings.pairing");
        PairingHint.Text = labels.Label("settings.pairing_hint");
        ViewHeading.Text = labels.Label("settings.view");
        SaveLastScreen.Header = labels.Label("settings.save_last_screen");
        DataSaver.Header = labels.Label("settings.data_saver");
        VersionHeading.Text = labels.Label("settings.version");
        CopyDiagnostics.Content = labels.Label("settings.copy_diagnostics");
        Licenses.Content = labels.Label("settings.licenses");
    }

    private Border ApprovalCard(ApprovalView approval, Labels labels)
    {
        var text = new StackPanel { Spacing = 2 };
        text.Children.Add(new TextBlock { Text = labels.Label("approval.header"), Style = NamedStyle("CaptionTextBlockStyle") });
        text.Children.Add(new TextBlock { Text = approval.Title, Style = NamedStyle("BodyStrongTextBlockStyle"), TextWrapping = TextWrapping.Wrap });
        var code = new TextBlock { Text = approval.Code.Grouped, FontFamily = new Microsoft.UI.Xaml.Media.FontFamily("Consolas"), FontSize = 28 };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(code, approval.Code.Spoken);
        text.Children.Add(code);
        var deny = new Button { Content = labels.Label("approval.deny") };
        deny.Click += (_, _) => core.Send(approval.Deny);
        var approve = new Button { Content = labels.Label("approval.approve"), Style = NamedStyle("AccentButtonStyle") };
        approve.Click += (_, _) => core.Send(approval.Approve);
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        buttons.Children.Add(deny);
        buttons.Children.Add(approve);
        text.Children.Add(buttons);
        return new Border { Style = (Style)Resources["SettingsCard"], Child = text };
    }

    private Grid ApprovedRow(ApprovedDevice device, Labels labels)
    {
        var row = new Grid();
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var names = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        names.Children.Add(new TextBlock { Text = device.DeviceName });
        names.Children.Add(new TextBlock { Text = device.UserName, Style = NamedStyle("CaptionTextBlockStyle") });
        row.Children.Add(names);
        var remove = new Button { Content = labels.Label("settings.remove_device") };
        remove.Click += (_, _) => core.Send(new Intent { RemoveApprovedDevice = device.KeySha256 });
        Grid.SetColumn(remove, 1);
        row.Children.Add(remove);
        return row;
    }

    private async Task ShowPairing(string url)
    {
        if (url.Length == 0)
        {
            PairingCode.Source = null;
            return;
        }
        using var generator = new QRCodeGenerator();
        using var data = generator.CreateQrCode(url, QRCodeGenerator.ECCLevel.M);
        var png = new PngByteQRCode(data).GetGraphic(QrPixelsPerModule);
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream))
        {
            writer.WriteBytes(png);
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var image = new BitmapImage();
        await image.SetSourceAsync(stream);
        PairingCode.Source = image;
    }

    private void OnHostingToggled(object sender, RoutedEventArgs args)
    {
        if (Hosting.IsOn != (store.State.Host?.Enabled ?? false))
        {
            core.Send(new Intent { SetHostEnabled = Hosting.IsOn });
        }
    }

    private void OnRequireBiometricToggled(object sender, RoutedEventArgs args)
    {
        if (RequireBiometric.IsOn != (store.State.Host?.Settings?.RequireBiometric ?? false))
        {
            core.Send(Intents.RequireBiometric(store.State.Host?.Settings, RequireBiometric.IsOn));
        }
    }

    private void OnLockOnEndToggled(object sender, RoutedEventArgs args)
    {
        if (LockOnEnd.IsOn != (store.State.Host?.Settings?.LockOnEnd ?? false))
        {
            core.Send(Intents.LockOnEnd(store.State.Host?.Settings, LockOnEnd.IsOn));
        }
    }

    private void OnSaveLastScreenToggled(object sender, RoutedEventArgs args)
    {
        if (SaveLastScreen.IsOn != (store.State.Settings?.SaveLastScreen ?? false))
        {
            core.Send(Intents.SaveLastScreen(store.State.Settings, SaveLastScreen.IsOn));
        }
    }

    private void OnDataSaverToggled(object sender, RoutedEventArgs args)
    {
        if (DataSaver.IsOn != (store.State.Settings?.DataSaver ?? false))
        {
            core.Send(Intents.DataSaver(store.State.Settings, DataSaver.IsOn));
        }
    }

    private void OnCopyDiagnostics(object sender, RoutedEventArgs args) => core.Send(new Intent { CopyDiagnostics = new Empty() });

    private void OnLicenses(object sender, RoutedEventArgs args) => core.Send(new Intent { OpenHelp = "settings.licenses" });
}
