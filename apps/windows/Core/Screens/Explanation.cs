using Openremote.Ui.V1;

namespace OpenRemote.Core.Screens;

public sealed record Explanation(string Title, Remedy? Remedy)
{
    public static Explanation? Of(Problem? problem) =>
        problem is null ? null : new(problem.Title, problem.Remedy);

    public static Explanation Of(HiddenMachine hidden) => new(hidden.Title, hidden.Remedy);

    public static Explanation Of(EndCause cause) => new(cause.Title, cause.Remedy);
}
