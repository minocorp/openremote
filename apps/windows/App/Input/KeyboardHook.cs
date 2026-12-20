using System.Runtime.InteropServices;
using OpenRemote.Core;

namespace OpenRemote.App.Input;

internal sealed unsafe partial class KeyboardHook : IDisposable
{
    private const int LowLevelKeyboard = 13;
    private const nint KeyDown = 0x0100;
    private const nint SystemKeyDown = 0x0104;
    private const uint Extended = 0x01;
    private const uint Injected = 0x10;
    private static KeyboardHook? current;
    private readonly Action<uint, bool> key;
    private nint hook;

    private KeyboardHook(Action<uint, bool> key) => this.key = key;

    public static KeyboardHook Install(Action<uint, bool> key)
    {
        current?.Dispose();
        var installed = new KeyboardHook(key);
        current = installed;
        installed.hook = SetWindowsHookExW(LowLevelKeyboard, &Callback, GetModuleHandleW(null), 0);
        return installed;
    }

    public void Dispose()
    {
        if (hook != 0)
        {
            UnhookWindowsHookEx(hook);
            hook = 0;
        }
        if (current == this)
        {
            current = null;
        }
    }

    [UnmanagedCallersOnly]
    private static nint Callback(int code, nint message, nint data)
    {
        var info = (LowLevelKey*)data;
        if (code < 0 || current is not { } owner || (info->Flags & Injected) != 0)
        {
            return CallNextHookEx(0, code, message, data);
        }
        owner.key(Inputs.ScanCode(info->ScanCode, (info->Flags & Extended) != 0), message is KeyDown or SystemKeyDown);
        return 1;
    }

    [LibraryImport("user32.dll")]
    private static partial nint SetWindowsHookExW(int kind, delegate* unmanaged<int, nint, nint, nint> callback, nint module, uint thread);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool UnhookWindowsHookEx(nint hook);

    [LibraryImport("user32.dll")]
    private static partial nint CallNextHookEx(nint hook, int code, nint message, nint data);

    [LibraryImport("kernel32.dll", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint GetModuleHandleW(string? name);

    [StructLayout(LayoutKind.Sequential)]
    private struct LowLevelKey
    {
        public uint VirtualKey;
        public uint ScanCode;
        public uint Flags;
        public uint Time;
        public nuint Extra;
    }
}
