using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using OpenRemote.Core;
using Windows.Graphics;

namespace OpenRemote.App.Views;

internal sealed class HostWindow : Window
{
    private readonly CoreStore store;
    private readonly Func<Labels, string> title;

    public HostWindow(CoreStore store, Func<Labels, string> title, Page page)
    {
        this.store = store;
        this.title = title;
        Content = page;
        SystemBackdrop = new MicaBackdrop();
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "generated", "OpenRemote.ico"));
        AppWindow.Resize(new SizeInt32(640, 800));
        Title = title(store.Labels);
    }

    public void Render()
    {
        Title = title(store.Labels);
        (Content as IRendered)?.Render();
    }
}
