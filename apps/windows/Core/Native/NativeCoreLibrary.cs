using System.Runtime.InteropServices;

namespace OpenRemote.Core.Native;

public sealed unsafe partial class NativeCoreLibrary : ICoreLibrary
{
    private const string Library = "openremote";

    public nint New(delegate* unmanaged<nint, byte*, nuint, void> onMessage, nint context) =>
        OpenRemoteNew(onMessage, context);

    public void Send(nint core, ReadOnlySpan<byte> intent)
    {
        fixed (byte* bytes = intent)
        {
            OpenRemoteSend(core, bytes, (nuint)intent.Length);
        }
    }

    public void Input(nint core, ulong session, ReadOnlySpan<byte> input)
    {
        fixed (byte* bytes = input)
        {
            OpenRemoteInput(core, session, bytes, (nuint)input.Length);
        }
    }

    public int AttachSurface(nint core, ulong session, nint surface, uint width, uint height, uint scaleMilli) =>
        OpenRemoteAttachSurface(core, session, surface, width, height, scaleMilli);

    public void ResizeSurface(nint core, ulong session, uint width, uint height, uint scaleMilli) =>
        OpenRemoteResizeSurface(core, session, width, height, scaleMilli);

    public void DetachSurface(nint core, ulong session) => OpenRemoteDetachSurface(core, session);

    public void Free(nint core) => OpenRemoteFree(core);

    [LibraryImport(Library, EntryPoint = "openremote_new")]
    private static partial nint OpenRemoteNew(delegate* unmanaged<nint, byte*, nuint, void> onMessage, nint context);

    [LibraryImport(Library, EntryPoint = "openremote_send")]
    private static partial void OpenRemoteSend(nint core, byte* intent, nuint length);

    [LibraryImport(Library, EntryPoint = "openremote_input")]
    private static partial void OpenRemoteInput(nint core, ulong session, byte* input, nuint length);

    [LibraryImport(Library, EntryPoint = "openremote_attach_surface")]
    private static partial int OpenRemoteAttachSurface(
        nint core,
        ulong session,
        nint surface,
        uint width,
        uint height,
        uint scaleMilli);

    [LibraryImport(Library, EntryPoint = "openremote_resize_surface")]
    private static partial void OpenRemoteResizeSurface(nint core, ulong session, uint width, uint height, uint scaleMilli);

    [LibraryImport(Library, EntryPoint = "openremote_detach_surface")]
    private static partial void OpenRemoteDetachSurface(nint core, ulong session);

    [LibraryImport(Library, EntryPoint = "openremote_free")]
    private static partial void OpenRemoteFree(nint core);
}
