using Openremote.Ui.V1;

namespace OpenRemote.Core;

public readonly record struct SurfaceSize(uint Width, uint Height, uint ScaleMilli)
{
    public static SurfaceSize FromDips(double width, double height, double scale) =>
        new(Pixels(width, scale), Pixels(height, scale), (uint)Math.Round(Math.Max(scale, 0) * 1000));

    private static uint Pixels(double dips, double scale) => (uint)Math.Round(Math.Max(dips * scale, 0));
}

public static class SurfacePoints
{
    public static SurfacePoint FromDips(double x, double y, double scale) =>
        new() { X = (float)(x * scale), Y = (float)(y * scale) };
}
