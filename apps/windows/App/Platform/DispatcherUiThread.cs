using Microsoft.UI.Dispatching;
using OpenRemote.Core;

namespace OpenRemote.App.Platform;

internal sealed class DispatcherUiThread(DispatcherQueue queue) : IUiThread
{
    public void Post(Action action) => queue.TryEnqueue(() => action());
}
