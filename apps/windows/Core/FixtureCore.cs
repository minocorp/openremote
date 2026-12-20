using Google.Protobuf;
using Openremote.Ui.V1;
using Path = System.IO.Path;

namespace OpenRemote.Core;

public sealed class FixtureCore : ICoreChannel
{
    private readonly List<Intent> sent = [];
    private readonly List<(ulong Session, Input Input)> inputs = [];

    public FixtureCore(AppState state, Action<FromCore> receive) => receive(new FromCore { State = state });

    public IReadOnlyList<Intent> Sent => sent;

    public IReadOnlyList<(ulong Session, Input Input)> Inputs => inputs;

    public void Send(Intent intent) => sent.Add(intent);

    public void Input(ulong session, Input input) => inputs.Add((session, input));

    public SurfaceStatus Attach(ulong session, nint surface, SurfaceSize size) => SurfaceStatus.NoCore;

    public void Resize(ulong session, SurfaceSize size)
    {
    }

    public void Detach(ulong session)
    {
    }

    public static AppState Load(string statePath)
    {
        var full = Path.GetFullPath(statePath);
        var folder = Path.GetDirectoryName(full) ?? full;
        var state = JsonParser.Default.Parse<AppState>(File.ReadAllText(full));
        foreach (var machine in state.Machines)
        {
            machine.ThumbnailPath = Locate(folder, machine.ThumbnailPath);
        }
        foreach (var session in state.Sessions)
        {
            session.ThumbnailPath = Locate(folder, session.ThumbnailPath);
        }
        return state;
    }

    private static string Locate(string folder, string path) =>
        path.Length > 0 ? Path.GetFullPath(Path.Combine(folder, path)) : path;
}
