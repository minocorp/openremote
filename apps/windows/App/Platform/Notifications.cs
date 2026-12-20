using Microsoft.Windows.AppNotifications;
using Microsoft.Windows.AppNotifications.Builder;
using OpenRemote.Core;
using Openremote.Ui.V1;

namespace OpenRemote.App.Platform;

internal sealed class Notifications : IDisposable
{
    private const string IntentArgument = "intent";
    private readonly ICoreChannel core;
    private readonly IUiThread ui;
    private readonly Action open;

    public Notifications(ICoreChannel core, IUiThread ui, Action open)
    {
        this.core = core;
        this.ui = ui;
        this.open = open;
        AppNotificationManager.Default.NotificationInvoked += OnInvoked;
        AppNotificationManager.Default.Register();
    }

    public void Show(Notice notice)
    {
        var builder = new AppNotificationBuilder().AddText(notice.Title).SetTag(notice.Id);
        foreach (var action in notice.Actions)
        {
            builder.AddButton(new AppNotificationButton(action.Text).AddArgument(IntentArgument, Intents.Encode(action.Send)));
        }
        var notification = builder.BuildNotification();
        notification.Priority = notice.Urgent ? AppNotificationPriority.High : AppNotificationPriority.Default;
        AppNotificationManager.Default.Show(notification);
    }

    public void Dispose()
    {
        AppNotificationManager.Default.NotificationInvoked -= OnInvoked;
        AppNotificationManager.Default.Unregister();
    }

    private void OnInvoked(AppNotificationManager sender, AppNotificationActivatedEventArgs args)
    {
        ui.Post(() =>
        {
            if (args.Arguments.TryGetValue(IntentArgument, out var encoded))
            {
                core.Send(Intents.Decode(encoded));
            }
            else
            {
                open();
            }
        });
    }
}
