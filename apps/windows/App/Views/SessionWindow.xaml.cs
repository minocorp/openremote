using Microsoft.UI.Dispatching;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Imaging;
using OpenRemote.App.Input;
using OpenRemote.App.Platform;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;
using Openremote.Wire.V1;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Windows.System;
using WinRT.Interop;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;
using Visibility = Microsoft.UI.Xaml.Visibility;
using Path = System.IO.Path;
using Phase = Openremote.Ui.V1.SessionPhase.PhaseOneofCase;

namespace OpenRemote.App.Views;

public sealed partial class SessionWindow : Window
{
    private readonly CoreStore store;
    private readonly ICoreChannel core;
    private readonly ulong id;
    private readonly HeldKeys keys = new();
    private readonly SessionTools tools;
    private readonly CursorController cursor;
    private readonly DispatcherQueueTimer progressDelay;
    private readonly DispatcherQueueTimer capsuleDwell;
    private readonly DispatcherQueueTimer capsuleHold;
    private readonly DispatcherQueueTimer noticeCollapse;
    private SessionScreen? screen;
    private KeyboardHook? hook;
    private bool attached;
    private bool fromCore;
    private bool foreground;
    private bool progressDue;
    private string? announced;
    private Explanation? notice;
    private uint incoming;

    internal SessionWindow(CoreStore store, ICoreChannel core, ulong id)
    {
        this.store = store;
        this.core = core;
        this.id = id;
        InitializeComponent();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(Bar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "generated", "OpenRemote.ico"));
        cursor = new CursorController(WindowNative.GetWindowHandle(this));
        tools = new SessionTools(core, id, WindowNative.GetWindowHandle(this), () => Close());
        progressDelay = Timer("SessionProgressDelayMs", () =>
        {
            progressDue = true;
            Render();
        });
        capsuleDwell = Timer("CapsuleRevealDwellMs", () => Capsule.Visibility = Visibility.Visible);
        capsuleHold = Timer("CapsuleFilesRevealMs", () => Capsule.Visibility = Visibility.Collapsed);
        noticeCollapse = Timer("NoticeCollapseMs", () => Notice.IsOpen = false);
        progressDelay.Start();
        Place(false);
        Activated += (_, change) => OnActivated(change.WindowActivationState != WindowActivationState.Deactivated);
        Closed += (_, _) => OnClosed();
        Render();
    }

    public void Render()
    {
        if (store.Sessions.FirstOrDefault(candidate => candidate.View.Id == id) is not { } next)
        {
            return;
        }
        screen = next;
        Title = next.View.Title;
        Bar.Title = next.View.Title;
        AutomationProperties.SetName(Surface, next.View.ScreenLabel);
        tools.Render(next, store.Labels);
        RenderStage(next);
        RenderNotice(next);
        RenderKeyboard(next);
        RevealForFiles(next);
        Announce(next.View.Stage?.Text ?? "");
    }

    public void CloseFromCore()
    {
        fromCore = true;
        Close();
    }

    public void ApplyCursor(CursorUpdate update)
    {
        switch (update.UpdateCase)
        {
            case CursorUpdate.UpdateOneofCase.Shape:
                cursor.Remember(update.Shape);
                break;
            case CursorUpdate.UpdateOneofCase.Set:
                cursor.Use(update.Set);
                break;
            case CursorUpdate.UpdateOneofCase.Moved:
                cursor.MoveTo(Surface, update.Moved, Surface.CompositionScaleX);
                break;
        }
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private DispatcherQueueTimer Timer(string token, Action tick)
    {
        var timer = DispatcherQueue.CreateTimer();
        timer.Interval = Tokens.Duration(token);
        timer.IsRepeating = false;
        timer.Tick += (_, _) => tick();
        return timer;
    }

    private void RenderStage(SessionScreen next)
    {
        var phase = next.View.Phase?.PhaseCase ?? Phase.None;
        var stage = next.View.Stage ?? new StageView();
        var starting = phase is Phase.None or Phase.Starting or Phase.Authenticating;
        var asking = phase is Phase.AwaitingApproval or Phase.AwaitingTakeOver;
        if (!starting)
        {
            progressDelay.Stop();
        }
        BackdropImage.Visibility = Shown((starting || asking) && next.Thumbnail is not null);
        BackdropImage.Opacity = stage.Backdrop == StageBackdrop.Blurred ? 0.3 : 1;
        if (next.Thumbnail is { } path && BackdropImage.Source is null)
        {
            BackdropImage.Source = new BitmapImage(new Uri(path));
        }
        Surface.Opacity = stage.Backdrop == StageBackdrop.Faded ? 0.5 : 1;
        Progress.IsActive = (starting && progressDue) || phase == Phase.Reconnecting;
        Progress.Visibility = Shown(Progress.IsActive);
        AutomationProperties.SetName(Progress, stage.Text);
        Overlay.Visibility = Shown(Progress.IsActive || asking);
        StageText.Text = stage.Text;
        StageText.Visibility = Shown(!starting);
        Code.Text = stage.Code?.Grouped ?? "";
        Code.Visibility = Shown(stage.Code is not null);
        AutomationProperties.SetName(Code, stage.Code?.Spoken ?? "");
        var labels = store.Labels;
        (string? primary, string? secondary) = phase switch
        {
            Phase.AwaitingApproval => (null, labels.Label("phase.awaiting_approval.action")),
            Phase.AwaitingTakeOver => (labels.Label("phase.awaiting_take_over.action"), labels.Label("phase.awaiting_take_over.cancel")),
            Phase.Reconnecting => (null, labels.Label("phase.reconnecting.action")),
            _ => (null, null),
        };
        Primary.Content = primary;
        Primary.Visibility = Shown(primary is not null);
        Secondary.Content = secondary;
        Secondary.Visibility = Shown(secondary is not null);
    }

    private void RenderNotice(SessionScreen next)
    {
        if (next.Notice == notice)
        {
            return;
        }
        notice = next.Notice;
        Notice.Message = notice?.Title ?? "";
        Notice.IsOpen = notice is not null;
        NoticeAction.Content = notice?.Remedy?.Text;
        NoticeAction.Visibility = Shown(notice?.Remedy is not null);
        noticeCollapse.Stop();
        if (notice is not null)
        {
            noticeCollapse.Start();
        }
    }

    private void RenderKeyboard(SessionScreen next)
    {
        var wanted = foreground && next.GrabsKeyboard;
        if (wanted && hook is null)
        {
            hook = KeyboardHook.Install(OnHookedKey);
        }
        else if (!wanted && hook is not null)
        {
            hook.Dispose();
            hook = null;
            Release();
        }
    }

    private void RevealForFiles(SessionScreen next)
    {
        var badge = next.View.Tools?.FilesBadge ?? 0;
        if (badge > incoming && IsFullScreen)
        {
            Capsule.Visibility = Visibility.Visible;
            capsuleHold.Start();
        }
        incoming = badge;
    }

    private void Announce(string text)
    {
        if (text.Length == 0 || text == announced)
        {
            return;
        }
        announced = text;
        var peer = FrameworkElementAutomationPeer.FromElement(Stage) ?? FrameworkElementAutomationPeer.CreatePeerForElement(Stage);
        peer?.RaiseNotificationEvent(AutomationNotificationKind.Other, AutomationNotificationProcessing.ImportantMostRecent, text, "session");
    }

    private bool IsFullScreen => AppWindow.Presenter.Kind == AppWindowPresenterKind.FullScreen;

    private void Place(bool fullScreen)
    {
        AppWindow.SetPresenter(fullScreen ? AppWindowPresenterKind.FullScreen : AppWindowPresenterKind.Overlapped);
        Bar.Visibility = Shown(!fullScreen);
        BarTools.Children.Clear();
        CapsuleTools.Children.Clear();
        var target = fullScreen ? CapsuleTools : BarTools;
        foreach (var tool in tools.Buttons(fullScreen))
        {
            target.Children.Add(tool);
        }
        Capsule.Visibility = Visibility.Collapsed;
    }

    private void OnActivated(bool active)
    {
        foreground = active;
        if (!active)
        {
            Release();
        }
        if (screen is { } current)
        {
            RenderKeyboard(current);
        }
    }

    private void OnClosed()
    {
        hook?.Dispose();
        hook = null;
        cursor.Dispose();
        if (attached)
        {
            core.Detach(id);
        }
        if (!fromCore && screen?.View.Close is { } close)
        {
            core.Send(close);
        }
    }

    private SurfaceSize MeasureSurface() =>
        SurfaceSize.FromDips(Surface.ActualWidth, Surface.ActualHeight, Surface.CompositionScaleX);

    private void AttachOrResize()
    {
        var size = MeasureSurface();
        if (size.Width == 0 || size.Height == 0)
        {
            return;
        }
        if (attached)
        {
            core.Resize(id, size);
            return;
        }
        attached = SwapChainPanels.WithNative(Surface, native => core.Attach(id, native, size)) == SurfaceStatus.Attached;
        Surface.Focus(FocusState.Programmatic);
    }

    private void OnSurfaceSizeChanged(object sender, SizeChangedEventArgs args) => AttachOrResize();

    private void OnCompositionScaleChanged(SwapChainPanel sender, object args) => AttachOrResize();

    private SurfacePoint Point(PointerRoutedEventArgs args)
    {
        var position = args.GetCurrentPoint(Surface).Position;
        return SurfacePoints.FromDips(position.X, position.Y, Surface.CompositionScaleX);
    }

    private void Send(Openremote.Ui.V1.Input input)
    {
        if (screen is { TakesInput: true })
        {
            core.Input(id, input);
        }
    }

    private void Release()
    {
        core.Input(id, Inputs.ReleaseAll());
        keys.Clear();
    }

    private void OnPointerEntered(object sender, PointerRoutedEventArgs args) => cursor.Inside = true;

    private void OnPointerExited(object sender, PointerRoutedEventArgs args) => cursor.Inside = false;

    private void OnPointerMoved(object sender, PointerRoutedEventArgs args)
    {
        Send(Inputs.Pointer(Point(args)));
        args.Handled = true;
    }

    private void OnPointerPressed(object sender, PointerRoutedEventArgs args)
    {
        Surface.Focus(FocusState.Pointer);
        Surface.CapturePointer(args.Pointer);
        SendButton(args, true);
    }

    private void OnPointerReleased(object sender, PointerRoutedEventArgs args)
    {
        SendButton(args, false);
        Surface.ReleasePointerCapture(args.Pointer);
    }

    private void SendButton(PointerRoutedEventArgs args, bool down)
    {
        var point = args.GetCurrentPoint(Surface);
        var button = point.Properties.PointerUpdateKind switch
        {
            PointerUpdateKind.LeftButtonPressed or PointerUpdateKind.LeftButtonReleased => ButtonKind.Left,
            PointerUpdateKind.RightButtonPressed or PointerUpdateKind.RightButtonReleased => ButtonKind.Right,
            PointerUpdateKind.MiddleButtonPressed or PointerUpdateKind.MiddleButtonReleased => ButtonKind.Middle,
            PointerUpdateKind.XButton1Pressed or PointerUpdateKind.XButton1Released => ButtonKind.Back,
            PointerUpdateKind.XButton2Pressed or PointerUpdateKind.XButton2Released => ButtonKind.Forward,
            _ => ButtonKind.Unspecified,
        };
        Send(Inputs.Button(button, down, SurfacePoints.FromDips(point.Position.X, point.Position.Y, Surface.CompositionScaleX)));
        args.Handled = true;
    }

    private void OnPointerWheelChanged(object sender, PointerRoutedEventArgs args)
    {
        var properties = args.GetCurrentPoint(Surface).Properties;
        Send(Inputs.Wheel(properties.MouseWheelDelta, properties.IsHorizontalMouseWheel, Point(args)));
        args.Handled = true;
    }

    private void OnKeyDown(object sender, KeyRoutedEventArgs args)
    {
        args.Handled = true;
        if (args.Key == VirtualKey.F11 && screen is { GrabsKeyboard: false })
        {
            Place(!IsFullScreen);
            return;
        }
        if (hook is null)
        {
            Send(Inputs.Key(Inputs.ScanCode(args.KeyStatus.ScanCode, args.KeyStatus.IsExtendedKey), true, args.KeyStatus.WasKeyDown));
        }
    }

    private void OnKeyUp(object sender, KeyRoutedEventArgs args)
    {
        args.Handled = true;
        if (hook is null && args.Key != VirtualKey.F11)
        {
            Send(Inputs.Key(Inputs.ScanCode(args.KeyStatus.ScanCode, args.KeyStatus.IsExtendedKey), false, false));
        }
    }

    private void OnHookedKey(uint code, bool down) => Send(down ? keys.Down(code) : keys.Up(code));

    private void OnLostFocus(object sender, RoutedEventArgs args) => Release();

    private void OnStagePointerMoved(object sender, PointerRoutedEventArgs args)
    {
        if (!IsFullScreen)
        {
            return;
        }
        var y = args.GetCurrentPoint(Stage).Position.Y;
        if (y <= Tokens.Value("CapsuleRevealEdge"))
        {
            capsuleDwell.Start();
        }
        else if (y > Capsule.ActualHeight + Capsule.Margin.Top + Tokens.Value("SpaceL"))
        {
            capsuleDwell.Stop();
            Capsule.Visibility = Visibility.Collapsed;
        }
    }

    private void OnPrimary(object sender, RoutedEventArgs args) => core.Send(new Intent { TakeOver = id });

    private void OnSecondary(object sender, RoutedEventArgs args)
    {
        if (screen?.View.Close is { } close)
        {
            core.Send(close);
        }
    }

    private void OnNoticeAction(object sender, RoutedEventArgs args)
    {
        if (notice?.Remedy is { ActionCase: Remedy.ActionOneofCase.Send } remedy)
        {
            core.Send(remedy.Send);
        }
        Notice.IsOpen = false;
    }

    private bool AcceptsFiles => screen?.View.Tools is { Files.Length: > 0 };

    private void OnDragOver(object sender, DragEventArgs args)
    {
        if (AcceptsFiles && args.DataView.Contains(StandardDataFormats.StorageItems))
        {
            args.AcceptedOperation = DataPackageOperation.Copy;
        }
    }

    private async void OnDrop(object sender, DragEventArgs args)
    {
        if (!AcceptsFiles || !args.DataView.Contains(StandardDataFormats.StorageItems))
        {
            return;
        }
        var items = await args.DataView.GetStorageItemsAsync();
        tools.SendFiles(items.Select(item => item.Path));
    }
}
