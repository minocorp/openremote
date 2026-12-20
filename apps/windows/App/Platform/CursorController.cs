using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Openremote.Ui.V1;
using Openremote.Wire.V1;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace OpenRemote.App.Platform;

internal sealed partial class CursorController : IDisposable
{
    private const uint SetCursorMessage = 0x0020;
    private const int ClientArea = 1;
    private static readonly Dictionary<nint, CursorController> Owners = [];
    private readonly nint window;
    private readonly Dictionary<ulong, nint> shapes = [];
    private (ulong Id, bool Visible) wanted;
    private bool inside;

    public unsafe CursorController(nint window)
    {
        this.window = window;
        Owners[window] = this;
        SetWindowSubclass(window, &Subclass, 1, 0);
    }

    public bool Inside
    {
        set
        {
            inside = value;
            Apply();
        }
    }

    public async void Remember(CursorShape shape)
    {
        var (bgra, width, height) = await Decode(shape);
        var cursor = Create(bgra, width, height, shape.HotspotX, shape.HotspotY);
        if (shapes.Remove(shape.Id, out var old))
        {
            DestroyIcon(old);
        }
        shapes[shape.Id] = cursor;
        Apply();
    }

    public void Use(CursorSet set)
    {
        wanted = (set.Id, set.Visible);
        Apply();
    }

    public void MoveTo(UIElement surface, SurfacePoint point, double scale)
    {
        var at = surface.TransformToVisual(null).TransformPoint(new Windows.Foundation.Point(point.X / scale, point.Y / scale));
        var screen = new Point { X = (int)Math.Round(at.X * scale), Y = (int)Math.Round(at.Y * scale) };
        if (ClientToScreen(window, ref screen))
        {
            SetCursorPos(screen.X, screen.Y);
        }
    }

    public unsafe void Dispose()
    {
        RemoveWindowSubclass(window, &Subclass, 1);
        Owners.Remove(window);
        foreach (var cursor in shapes.Values)
        {
            DestroyIcon(cursor);
        }
        shapes.Clear();
    }

    private void Apply()
    {
        if (inside)
        {
            SetCursor(Current());
        }
    }

    private nint Current() => wanted.Visible ? shapes.GetValueOrDefault(wanted.Id) : 0;

    private static async Task<(byte[] Bgra, int Width, int Height)> Decode(CursorShape shape)
    {
        using var stream = new InMemoryRandomAccessStream();
        await stream.WriteAsync(shape.Png.ToByteArray().AsBuffer());
        stream.Seek(0);
        var decoder = await BitmapDecoder.CreateAsync(stream);
        var pixels = await decoder.GetPixelDataAsync(
            BitmapPixelFormat.Bgra8,
            BitmapAlphaMode.Straight,
            new BitmapTransform(),
            ExifOrientationMode.IgnoreExifOrientation,
            ColorManagementMode.DoNotColorManage);
        return (pixels.DetachPixelData(), (int)decoder.PixelWidth, (int)decoder.PixelHeight);
    }

    private static unsafe nint Create(byte[] bgra, int width, int height, uint hotspotX, uint hotspotY)
    {
        var mask = new byte[((width + 15) / 16) * 2 * height];
        fixed (byte* color = bgra)
        fixed (byte* bits = mask)
        {
            var info = new IconInfo
            {
                Icon = 0,
                HotspotX = hotspotX,
                HotspotY = hotspotY,
                Mask = CreateBitmap(width, height, 1, 1, bits),
                Color = CreateBitmap(width, height, 1, 32, color),
            };
            var cursor = CreateIconIndirect(&info);
            DeleteObject(info.Mask);
            DeleteObject(info.Color);
            return cursor;
        }
    }

    [UnmanagedCallersOnly]
    private static nint Subclass(nint window, uint message, nint wParam, nint lParam, nuint id, nuint data)
    {
        if (message == SetCursorMessage && (lParam & 0xFFFF) == ClientArea && Owners.TryGetValue(window, out var owner) && owner.inside)
        {
            SetCursor(owner.Current());
            return 1;
        }
        return DefSubclassProc(window, message, wParam, lParam);
    }

    [LibraryImport("comctl32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static unsafe partial bool SetWindowSubclass(nint window, delegate* unmanaged<nint, uint, nint, nint, nuint, nuint, nint> procedure, nuint id, nuint data);

    [LibraryImport("comctl32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static unsafe partial bool RemoveWindowSubclass(nint window, delegate* unmanaged<nint, uint, nint, nint, nuint, nuint, nint> procedure, nuint id);

    [LibraryImport("comctl32.dll")]
    private static partial nint DefSubclassProc(nint window, uint message, nint wParam, nint lParam);

    [LibraryImport("user32.dll")]
    private static partial nint SetCursor(nint cursor);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetCursorPos(int x, int y);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool ClientToScreen(nint window, ref Point point);

    [LibraryImport("user32.dll")]
    private static unsafe partial nint CreateIconIndirect(IconInfo* info);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyIcon(nint icon);

    [LibraryImport("gdi32.dll")]
    private static unsafe partial nint CreateBitmap(int width, int height, uint planes, uint bitsPerPixel, void* bits);

    [LibraryImport("gdi32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DeleteObject(nint handle);

    [StructLayout(LayoutKind.Sequential)]
    private struct Point
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct IconInfo
    {
        public int Icon;
        public uint HotspotX;
        public uint HotspotY;
        public nint Mask;
        public nint Color;
    }
}
