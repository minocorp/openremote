using Openremote.Ui.V1;
using Openremote.Wire.V1;

namespace OpenRemote.Core.Tests;

public sealed class InputTests
{
    [Theory]
    [InlineData(0x1Eu, false, 0x1Eu)]
    [InlineData(0x5Bu, true, 0xE05Bu)]
    [InlineData(0x1Du, true, 0xE01Du)]
    [InlineData(0x38u, false, 0x38u)]
    public void Extended_keys_carry_the_e0_prefix_in_their_scan_code(uint scanCode, bool extended, uint code)
    {
        Assert.Equal(code, Inputs.ScanCode(scanCode, extended));
    }

    [Fact]
    public void A_key_pressed_again_before_release_is_a_repeat()
    {
        var keys = new HeldKeys();

        Assert.False(keys.Down(0x1E).Key.Repeat);
        Assert.True(keys.Down(0x1E).Key.Repeat);
        Assert.False(keys.Down(0x30).Key.Repeat);
        Assert.Equal(new Input.Types.Key { Code = 0x1E }, keys.Up(0x1E).Key);
        Assert.False(keys.Down(0x1E).Key.Repeat);
        keys.Clear();
        Assert.False(keys.Down(0x30).Key.Repeat);
    }

    [Theory]
    [InlineData(120, false, 0f, 1f)]
    [InlineData(-240, false, 0f, -2f)]
    [InlineData(60, true, 0.5f, 0f)]
    public void Wheel_notches_become_lines_in_the_direction_the_system_gave(int delta, bool horizontal, float dx, float dy)
    {
        var at = new SurfacePoint { X = 10, Y = 20 };

        var scroll = Inputs.Wheel(delta, horizontal, at).Scroll;

        Assert.Equal((dx, dy, ScrollUnit.Line, at), (scroll.Dx, scroll.Dy, scroll.Unit, scroll.At));
    }

    [Fact]
    public void Buttons_and_pointer_moves_carry_the_surface_point()
    {
        var at = new SurfacePoint { X = 1, Y = 2 };

        Assert.Equal(new Input.Types.Button { Button_ = ButtonKind.Right, Down = true, At = at }, Inputs.Button(ButtonKind.Right, true, at).Button);
        Assert.Equal(at, Inputs.Pointer(at).Pointer);
        Assert.Equal(Input.InputOneofCase.ReleaseAll, Inputs.ReleaseAll().InputCase);
    }

    [Theory]
    [InlineData(800, 600, 1.5, 1200u, 900u, 1500u)]
    [InlineData(1093.4, 614.2, 1.25, 1367u, 768u, 1250u)]
    [InlineData(-5, 10, 1, 0u, 10u, 1000u)]
    public void Surface_sizes_are_physical_pixels_with_the_scale_in_thousandths(
        double width,
        double height,
        double scale,
        uint pixelsWide,
        uint pixelsHigh,
        uint scaleMilli)
    {
        Assert.Equal(new SurfaceSize(pixelsWide, pixelsHigh, scaleMilli), SurfaceSize.FromDips(width, height, scale));
    }

    [Fact]
    public void Surface_points_are_physical_pixels()
    {
        Assert.Equal(new SurfacePoint { X = 15, Y = 30 }, SurfacePoints.FromDips(10, 20, 1.5));
    }
}
