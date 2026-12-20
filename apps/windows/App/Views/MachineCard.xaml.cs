using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Animation;
using Microsoft.UI.Xaml.Media.Imaging;
using OpenRemote.App.Platform;
using OpenRemote.Core;
using Openremote.Ui.V1;
using Openremote.Wire.V1;
using Visibility = Microsoft.UI.Xaml.Visibility;
using Windows.UI.ViewManagement;

namespace OpenRemote.App.Views;

public sealed partial class MachineCard : UserControl
{
    public static readonly DependencyProperty CardProperty = DependencyProperty.Register(
        nameof(Card),
        typeof(Machine),
        typeof(MachineCard),
        new PropertyMetadata(null, (owner, _) => ((MachineCard)owner).Render()));

    private static readonly UISettings Motion = new();
    private readonly PulseGate pulses = new(Tokens.Duration("PresencePulseMinIntervalMs"));
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private (string? Path, ulong Version) thumbnail;

    public MachineCard()
    {
        InitializeComponent();
        var gap = Tokens.Value("CardGap");
        var chip = Tokens.Value("PresenceChip");
        var ring = chip + (2 * (Tokens.Value("PresenceRing") + Tokens.Value("PresenceRingGap")));
        Root.Margin = new Thickness(0, 0, gap, gap);
        Frame.CornerRadius = new CornerRadius(Tokens.Value("RadiusThumb"));
        Presence.Width = ring;
        Presence.Height = ring;
        Presence.Margin = new Thickness(0, Tokens.Value("PresenceInset"), Tokens.Value("PresenceInset"), 0);
        Ring.StrokeThickness = Tokens.Value("PresenceRing");
        Pulse.StrokeThickness = Tokens.Value("PresenceRing");
        Chip.Width = chip;
        Chip.Height = chip;
    }

    public Machine? Card
    {
        get => (Machine?)GetValue(CardProperty);
        set => SetValue(CardProperty, value);
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private static string Glyph(Os os) =>
        os switch
        {
            Os.Ios => "\uE8EA",
            Os.Ipados => "\uE70A",
            _ => "\uE7F4",
        };

    private void Render()
    {
        if (Card is not { } machine)
        {
            return;
        }
        var face = machine.Card ?? new CardFace();
        Title.Text = machine.Name;
        ToolTipService.SetToolTip(this, face.Tooltip);
        Root.Opacity = face.MarkCase == CardFace.MarkOneofCase.Dimmed ? Tokens.Value("PresenceDimOffline") : 1;
        Lock.Visibility = Shown(face.MarkCase == CardFace.MarkOneofCase.Locked);
        Attention.Visibility = Shown(face.MarkCase == CardFace.MarkOneofCase.Attention);
        Thumbnail.Visibility = Shown(face.MarkCase != CardFace.MarkOneofCase.Locked);
        var path = machine.ThumbnailPath.Length > 0 ? machine.ThumbnailPath : null;
        if (thumbnail != (path, machine.ThumbnailVersion))
        {
            thumbnail = (path, machine.ThumbnailVersion);
            Thumbnail.Source = path is null
                ? null
                : new BitmapImage { CreateOptions = BitmapCreateOptions.IgnoreImageCache, UriSource = new Uri(path) };
        }
        Presence.Visibility = Shown(face.Presence is not null);
        if (face.Presence is not { } presence)
        {
            return;
        }
        Ring.Visibility = Shown(presence.Ring);
        Initial.Text = presence.Initial;
        Initial.Visibility = Shown(presence.FaceCase == CardPresence.FaceOneofCase.Initial);
        DeviceIcon.Glyph = Glyph(presence.Device);
        DeviceIcon.Visibility = Shown(presence.FaceCase == CardPresence.FaceOneofCase.Device);
        if (pulses.Next(machine.InputPulse, clock.Elapsed))
        {
            PlayPulse(!Motion.AnimationsEnabled);
        }
    }

    private void PlayPulse(bool reduced)
    {
        var story = new Storyboard();
        var from = Tokens.Value("PresencePulseOpacityFrom");
        if (reduced)
        {
            Add(story, Pulse, "Opacity", from, 0, Tokens.Duration("PresencePulseReducedDurationMs"), null);
        }
        else
        {
            var duration = Tokens.Duration("PresencePulseDurationMs");
            var ease = new ExponentialEase { EasingMode = EasingMode.EaseOut };
            var scale = Tokens.Value("PresencePulseScale");
            Add(story, Pulse, "Opacity", from, 0, duration, ease);
            Add(story, PulseScale, "ScaleX", 1, scale, duration, ease);
            Add(story, PulseScale, "ScaleY", 1, scale, duration, ease);
        }
        story.Begin();
    }

    private static void Add(Storyboard story, DependencyObject target, string property, double from, double to, TimeSpan duration, EasingFunctionBase? ease)
    {
        var animation = new DoubleAnimation { From = from, To = to, Duration = duration, EasingFunction = ease };
        Storyboard.SetTarget(animation, target);
        Storyboard.SetTargetProperty(animation, property);
        story.Children.Add(animation);
    }
}
