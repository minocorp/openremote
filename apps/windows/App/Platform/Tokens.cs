using Microsoft.UI.Xaml;

namespace OpenRemote.App.Platform;

internal static class Tokens
{
    public static double Value(string key) => (double)Application.Current.Resources[key];

    public static TimeSpan Duration(string key) => TimeSpan.FromMilliseconds(Value(key));
}
