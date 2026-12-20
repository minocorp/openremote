using System.Runtime.InteropServices;
using Google.Protobuf;
using OpenRemote.Core.Native;
using Openremote.Ui.V1;

namespace OpenRemote.Core;

public sealed unsafe class OpenRemoteCore : ICoreChannel, IDisposable
{
    private readonly ICoreLibrary library;
    private readonly IUiThread ui;
    private readonly Action<FromCore> receive;
    private GCHandle self;
    private nint core;

    public OpenRemoteCore(ICoreLibrary library, IUiThread ui, Action<FromCore> receive)
    {
        this.library = library;
        this.ui = ui;
        this.receive = receive;
        self = GCHandle.Alloc(this);
        core = library.New(&OnMessage, GCHandle.ToIntPtr(self));
        if (core == 0)
        {
            self.Free();
            throw new InvalidOperationException("openremote_new returned no core");
        }
    }

    public void Send(Intent intent) => library.Send(Handle, intent.ToByteArray());

    public void Input(ulong session, Input input) => library.Input(Handle, session, input.ToByteArray());

    public SurfaceStatus Attach(ulong session, nint surface, SurfaceSize size) =>
        (SurfaceStatus)library.AttachSurface(Handle, session, surface, size.Width, size.Height, size.ScaleMilli);

    public void Resize(ulong session, SurfaceSize size) =>
        library.ResizeSurface(Handle, session, size.Width, size.Height, size.ScaleMilli);

    public void Detach(ulong session) => library.DetachSurface(Handle, session);

    public void Dispose()
    {
        if (core == 0)
        {
            return;
        }
        library.Free(core);
        core = 0;
        self.Free();
    }

    private nint Handle
    {
        get
        {
            ObjectDisposedException.ThrowIf(core == 0, this);
            return core;
        }
    }

    [UnmanagedCallersOnly]
    private static void OnMessage(nint context, byte* bytes, nuint length)
    {
        if (GCHandle.FromIntPtr(context).Target is not OpenRemoteCore owner)
        {
            return;
        }
        var message = FromCore.Parser.ParseFrom(new ReadOnlySpan<byte>(bytes, checked((int)length)));
        owner.ui.Post(() => owner.receive(message));
    }
}
