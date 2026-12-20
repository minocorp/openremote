using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using OpenRemote.Core;
using Windows.Graphics;

namespace OpenRemote.App.Views;

internal sealed class MainWindow : Window
{
    private readonly HomePage page;

    public MainWindow(CoreStore store, ICoreChannel core)
    {
        page = new HomePage(store, core);
        Title = "OpenRemote";
        Content = page;
        SystemBackdrop = new MicaBackdrop();
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "generated", "OpenRemote.ico"));
        AppWindow.Resize(new SizeInt32(1100, 760));
        AppWindow.Closing += (_, args) =>
        {
            args.Cancel = true;
            AppWindow.Hide();
        };
    }

    public bool IsShown =>
        AppWindow.IsVisible && AppWindow.Presenter is not OverlappedPresenter { State: OverlappedPresenterState.Minimized };

    public void Render() => page.Render();
}
