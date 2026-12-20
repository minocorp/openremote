namespace OpenRemote.Core.Native;

public unsafe interface ICoreLibrary
{
    nint New(delegate* unmanaged<nint, byte*, nuint, void> onMessage, nint context);

    void Send(nint core, ReadOnlySpan<byte> intent);

    void Input(nint core, ulong session, ReadOnlySpan<byte> input);

    int AttachSurface(nint core, ulong session, nint surface, uint width, uint height, uint scaleMilli);

    void ResizeSurface(nint core, ulong session, uint width, uint height, uint scaleMilli);

    void DetachSurface(nint core, ulong session);

    void Free(nint core);
}
