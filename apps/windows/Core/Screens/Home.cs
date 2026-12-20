using Openremote.Ui.V1;

namespace OpenRemote.Core.Screens;

public sealed record Ending(Explanation Explanation, Intent Dismiss)
{
    public static Ending? Of(Machine machine) =>
        machine.Ending is { Cause: { } cause, Dismiss: { } dismiss } ? new(Explanation.Of(cause), dismiss) : null;
}

public sealed record HomeView(HomeLayout Layout, Explanation? Problem)
{
    public static HomeView Of(AppState state) => new(state.Home, Explanation.Of(state.Problem));
}
