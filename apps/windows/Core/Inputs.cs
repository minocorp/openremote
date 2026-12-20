using Google.Protobuf.WellKnownTypes;
using Openremote.Ui.V1;
using Openremote.Wire.V1;

namespace OpenRemote.Core;

public static class Inputs
{
    public const uint ExtendedPrefix = 0xE000;
    public const int WheelNotch = 120;

    public static uint ScanCode(uint scanCode, bool extended) => extended ? scanCode | ExtendedPrefix : scanCode;

    public static Input Key(uint code, bool down, bool repeat) =>
        new() { Key = new Input.Types.Key { Code = code, Down = down, Repeat = repeat } };

    public static Input Pointer(SurfacePoint at) => new() { Pointer = at };

    public static Input Button(ButtonKind button, bool down, SurfacePoint at) =>
        new() { Button = new Input.Types.Button { Button_ = button, Down = down, At = at } };

    public static Input Wheel(int delta, bool horizontal, SurfacePoint at)
    {
        var lines = (float)delta / WheelNotch;
        return new Input
        {
            Scroll = new Input.Types.Scroll
            {
                Dx = horizontal ? lines : 0,
                Dy = horizontal ? 0 : lines,
                Unit = ScrollUnit.Line,
                At = at,
            },
        };
    }

    public static Input ReleaseAll() => new() { ReleaseAll = new Empty() };
}

public sealed class HeldKeys
{
    private readonly HashSet<uint> held = [];

    public Input Down(uint code) => Inputs.Key(code, true, !held.Add(code));

    public Input Up(uint code)
    {
        held.Remove(code);
        return Inputs.Key(code, false, false);
    }

    public void Clear() => held.Clear();
}
