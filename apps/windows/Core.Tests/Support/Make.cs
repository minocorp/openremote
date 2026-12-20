using Google.Protobuf.WellKnownTypes;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests.Support;

internal static class Make
{
    public static Machine Machine(string id, string name) =>
        new() { Id = id, Name = name, PrimaryAction = new Intent { Connect = id } };

    public static Remedy Help(string text, string key) => new() { Text = text, Send = new Intent { OpenHelp = key } };

    public static Remedy Close(string text) => new() { Text = text, Close = new Empty() };

    public static Problem Problem(string title, Remedy? remedy = null) => new() { Title = title, Remedy = remedy };

    public static Machine Ended(string id, string name, EndCause cause, ulong session) =>
        new() { Id = id, Name = name, Ending = new CardEnding { Cause = cause, Dismiss = new Intent { DismissSession = session } } };

    public static SessionView Session(ulong id, string machine, Action<SessionPhase> set)
    {
        var phase = new SessionPhase();
        set(phase);
        return new SessionView { Id = id, Machine = machine, Phase = phase };
    }
}
