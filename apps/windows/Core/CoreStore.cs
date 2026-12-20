using System.ComponentModel;
using System.Diagnostics.CodeAnalysis;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;

namespace OpenRemote.Core;

public sealed class CoreStore : INotifyPropertyChanged
{
    private static readonly PropertyChangedEventArgs Everything = new(string.Empty);
    private readonly IStringTable strings;

    public CoreStore(IStringTable strings)
    {
        this.strings = strings;
        Apply(new AppState());
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    public event Action<Notice>? NoticeArrived;

    public event Action<string>? UrlRequested;

    public event Action<CursorUpdate>? CursorChanged;

    public AppState State { get; private set; }

    public Labels Labels { get; private set; }

    public HomeView Home { get; private set; }

    public IReadOnlyList<SessionScreen> Sessions { get; private set; }

    public IReadOnlyList<ApprovalView> Approvals { get; private set; }

    public void Receive(FromCore message)
    {
        switch (message.MessageCase)
        {
            case FromCore.MessageOneofCase.State:
                Apply(message.State);
                PropertyChanged?.Invoke(this, Everything);
                break;
            case FromCore.MessageOneofCase.Notice:
                NoticeArrived?.Invoke(message.Notice);
                break;
            case FromCore.MessageOneofCase.OpenUrl:
                UrlRequested?.Invoke(message.OpenUrl);
                break;
            case FromCore.MessageOneofCase.Cursor:
                CursorChanged?.Invoke(message.Cursor);
                break;
        }
    }

    [MemberNotNull(nameof(State), nameof(Labels), nameof(Home), nameof(Sessions), nameof(Approvals))]
    private void Apply(AppState state)
    {
        State = state;
        Labels = new Labels(strings, state.Language);
        Home = HomeView.Of(state);
        Sessions = [.. state.Sessions.Select(session => new SessionScreen(session))];
        Approvals = ApprovalView.Of(state);
    }
}
