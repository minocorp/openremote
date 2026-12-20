using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;
using Visibility = Microsoft.UI.Xaml.Visibility;

namespace OpenRemote.App.Views;

public sealed partial class ProblemPanel : UserControl
{
    private Explanation? shown;

    public ProblemPanel() => InitializeComponent();

    public event Action<Intent>? Requested;

    public event Action? Done;

    public void Show(Explanation? next, Labels labels)
    {
        PinnedLabel.Text = labels.Label("problem.host_key_changed.pinned");
        ForgetButton.Content = labels.Label("problem.host_key_changed.forget");
        if (next == shown)
        {
            return;
        }
        shown = next;
        Heading.Text = next?.Title ?? "";
        ActionButton.Content = next?.Remedy?.Text;
        ActionButton.Visibility = Shown(next?.Remedy is not null);
        HostKey.Visibility = Visibility.Collapsed;
        Pinned.Text = next?.Remedy?.HostKey?.Pinned ?? "";
        ForgetButton.Visibility = Shown(next?.Remedy?.HostKey?.Forget is not null);
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private void OnAction(object sender, RoutedEventArgs args)
    {
        switch (shown?.Remedy)
        {
            case { ActionCase: Remedy.ActionOneofCase.Send } remedy:
                Requested?.Invoke(remedy.Send);
                Done?.Invoke();
                break;
            case { ActionCase: Remedy.ActionOneofCase.HostKey }:
                HostKey.Visibility = Visibility.Visible;
                ActionButton.Visibility = Visibility.Collapsed;
                break;
            default:
                Done?.Invoke();
                break;
        }
    }

    private void OnForget(object sender, RoutedEventArgs args)
    {
        if (shown?.Remedy?.HostKey?.Forget is { } forget)
        {
            Requested?.Invoke(forget);
            Done?.Invoke();
        }
    }
}
