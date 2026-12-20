using Openremote.Ui.V1;

namespace OpenRemote.Core;

public interface ICoreChannel
{
    void Send(Intent intent);

    void Input(ulong session, Input input);

    SurfaceStatus Attach(ulong session, nint surface, SurfaceSize size);

    void Resize(ulong session, SurfaceSize size);

    void Detach(ulong session);
}
