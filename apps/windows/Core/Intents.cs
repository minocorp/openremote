using Google.Protobuf;
using Openremote.Ipc.V1;
using Openremote.Ui.V1;
using DecideApproval = Openremote.Ui.V1.DecideApproval;

namespace OpenRemote.Core;

public static class Intents
{
    public static Intent RequireBiometric(HostSettings? current, bool on)
    {
        var next = current?.Clone() ?? new HostSettings();
        next.RequireBiometric = on;
        return new Intent { SetHostSettings = next };
    }

    public static Intent LockOnEnd(HostSettings? current, bool on)
    {
        var next = current?.Clone() ?? new HostSettings();
        next.LockOnEnd = on;
        return new Intent { SetHostSettings = next };
    }

    public static Intent SaveLastScreen(Settings? current, bool on)
    {
        var next = current?.Clone() ?? new Settings();
        next.SaveLastScreen = on;
        return new Intent { SetSettings = next };
    }

    public static Intent DataSaver(Settings? current, bool on)
    {
        var next = current?.Clone() ?? new Settings();
        next.DataSaver = on;
        return new Intent { SetSettings = next };
    }

    public static Intent SwapCommandControl(string machine, KeyboardPrefs? current, bool on)
    {
        var next = current?.Clone() ?? new KeyboardPrefs();
        next.SwapCommandControl = on;
        return new Intent { SetKeyboardPrefs = new SetKeyboardPrefs { Machine = machine, Prefs = next } };
    }

    public static Intent CapsLockSwitchesInput(string machine, KeyboardPrefs? current, bool on)
    {
        var next = current?.Clone() ?? new KeyboardPrefs();
        next.CapsLockSwitchesInput = on;
        return new Intent { SetKeyboardPrefs = new SetKeyboardPrefs { Machine = machine, Prefs = next } };
    }

    public static Intent FullKeyboard(ulong session, bool on) =>
        new() { SetFullKeyboard = new SessionFlag { Session = session, On = on } };

    public static Intent Decide(ByteString key, bool approve) =>
        new() { DecideApproval = new DecideApproval { KeySha256 = key, Approve = approve } };

    public static string Encode(Intent intent) => Convert.ToBase64String(intent.ToByteArray());

    public static Intent Decode(string encoded) => Intent.Parser.ParseFrom(Convert.FromBase64String(encoded));

    public static Intent Visibility(bool appActive, bool homeVisible) =>
        new() { Visibility = new Visibility { AppActive = appActive, HomeVisible = homeVisible } };
}
