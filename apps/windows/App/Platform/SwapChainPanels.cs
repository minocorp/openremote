using System.Runtime.InteropServices;
using Microsoft.UI.Xaml.Controls;
using WinRT;

namespace OpenRemote.App.Platform;

internal static class SwapChainPanels
{
    private static readonly Guid PanelNative = new("63aad0b8-7c24-40ff-85a8-640d944cc325");

    public static T WithNative<T>(SwapChainPanel panel, Func<nint, T> use)
    {
        var unknown = ((IWinRTObject)panel).NativeObject.ThisPtr;
        Marshal.ThrowExceptionForHR(Marshal.QueryInterface(unknown, in PanelNative, out var native));
        try
        {
            return use(native);
        }
        finally
        {
            Marshal.Release(native);
        }
    }
}
