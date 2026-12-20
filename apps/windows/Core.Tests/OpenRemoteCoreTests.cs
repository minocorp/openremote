using Google.Protobuf;
using OpenRemote.Core.Native;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests;

public sealed unsafe class OpenRemoteCoreTests
{
    [Fact]
    public void Messages_from_the_core_thread_reach_the_receiver_only_on_the_ui_thread()
    {
        var library = new FakeLibrary();
        var ui = new QueuedUi();
        var received = new List<FromCore>();
        using var core = new OpenRemoteCore(library, ui, received.Add);
        var message = new FromCore { OpenUrl = "https://example.com/help" };

        library.Deliver(message.ToByteArray());

        Assert.Empty(received);
        ui.RunAll();
        Assert.Equal([message], received);
    }

    [Fact]
    public void The_receiver_keeps_its_own_copy_of_the_bytes()
    {
        var library = new FakeLibrary();
        var ui = new QueuedUi();
        var received = new List<FromCore>();
        using var core = new OpenRemoteCore(library, ui, received.Add);
        var bytes = new FromCore { OpenUrl = "https://example.com/a" }.ToByteArray();

        library.Deliver(bytes);
        Array.Clear(bytes);
        ui.RunAll();

        Assert.Equal("https://example.com/a", received.Single().OpenUrl);
    }

    [Fact]
    public void Intents_and_inputs_go_to_the_core_as_protobuf_bytes()
    {
        var library = new FakeLibrary();
        using var core = new OpenRemoteCore(library, new QueuedUi(), _ => { });
        var intent = new Intent { Connect = "nMac" };
        var input = Inputs.Key(0x1E, true, false);

        core.Send(intent);
        core.Input(9, input);

        Assert.Equal(intent, Intent.Parser.ParseFrom(library.Sent.Single()));
        Assert.Equal((9UL, input), (library.Inputs.Single().Session, Openremote.Ui.V1.Input.Parser.ParseFrom(library.Inputs.Single().Bytes)));
    }

    [Theory]
    [InlineData(0, SurfaceStatus.Attached)]
    [InlineData(2, SurfaceStatus.UnknownSession)]
    [InlineData(3, SurfaceStatus.PresenterFailed)]
    [InlineData(5, SurfaceStatus.Panicked)]
    public void Surface_calls_pass_through_and_return_the_core_status(int code, SurfaceStatus status)
    {
        var library = new FakeLibrary { AttachResult = code };
        using var core = new OpenRemoteCore(library, new QueuedUi(), _ => { });

        Assert.Equal(status, core.Attach(4, 0x1234, new SurfaceSize(1200, 900, 1500)));
        core.Resize(4, new SurfaceSize(800, 600, 1000));
        core.Detach(4);

        Assert.Equal(
            ["attach 4 4660 1200x900@1500", "resize 4 800x600@1000", "detach 4"],
            library.SurfaceCalls);
    }

    [Fact]
    public void Disposing_frees_the_core_once_and_later_calls_fail()
    {
        var library = new FakeLibrary();
        var core = new OpenRemoteCore(library, new QueuedUi(), _ => { });

        core.Dispose();
        core.Dispose();

        Assert.Equal(1, library.Freed);
        Assert.Throws<ObjectDisposedException>(() => core.Send(new Intent { Connect = "nMac" }));
    }

    [Fact]
    public void A_core_that_does_not_start_is_an_error()
    {
        Assert.Throws<InvalidOperationException>(() => new OpenRemoteCore(new FakeLibrary { Fails = true }, new QueuedUi(), _ => { }));
    }

    private sealed class QueuedUi : IUiThread
    {
        private readonly Queue<Action> queue = new();

        public void Post(Action action) => queue.Enqueue(action);

        public void RunAll()
        {
            while (queue.TryDequeue(out var action))
            {
                action();
            }
        }
    }

    private sealed class FakeLibrary : ICoreLibrary
    {
        private delegate* unmanaged<nint, byte*, nuint, void> callback;
        private nint context;

        public bool Fails { get; init; }

        public int AttachResult { get; init; }

        public List<byte[]> Sent { get; } = [];

        public List<(ulong Session, byte[] Bytes)> Inputs { get; } = [];

        public List<string> SurfaceCalls { get; } = [];

        public int Freed { get; private set; }

        public nint New(delegate* unmanaged<nint, byte*, nuint, void> onMessage, nint context)
        {
            callback = onMessage;
            this.context = context;
            return Fails ? 0 : 0x42;
        }

        public void Deliver(byte[] bytes)
        {
            fixed (byte* pointer = bytes)
            {
                callback(context, pointer, (nuint)bytes.Length);
            }
        }

        public void Send(nint core, ReadOnlySpan<byte> intent) => Sent.Add(intent.ToArray());

        public void Input(nint core, ulong session, ReadOnlySpan<byte> input) => Inputs.Add((session, input.ToArray()));

        public int AttachSurface(nint core, ulong session, nint surface, uint width, uint height, uint scaleMilli)
        {
            SurfaceCalls.Add($"attach {session} {surface} {width}x{height}@{scaleMilli}");
            return AttachResult;
        }

        public void ResizeSurface(nint core, ulong session, uint width, uint height, uint scaleMilli) =>
            SurfaceCalls.Add($"resize {session} {width}x{height}@{scaleMilli}");

        public void DetachSurface(nint core, ulong session) => SurfaceCalls.Add($"detach {session}");

        public void Free(nint core) => Freed++;
    }
}
