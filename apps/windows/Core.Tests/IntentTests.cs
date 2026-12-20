using Openremote.Ipc.V1;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests;

public sealed class IntentTests
{
    [Fact]
    public void A_settings_toggle_changes_one_field_and_keeps_the_rest()
    {
        var host = new HostSettings { RequireBiometric = true, LockOnEnd = false };
        var viewer = new Settings { SaveLastScreen = true, DataSaver = false };
        var keyboard = new KeyboardPrefs { SwapCommandControl = true };

        Assert.Equal(new HostSettings { RequireBiometric = true, LockOnEnd = true }, Intents.LockOnEnd(host, true).SetHostSettings);
        Assert.Equal(new HostSettings(), Intents.RequireBiometric(host, false).SetHostSettings);
        Assert.Equal(new Settings { SaveLastScreen = true, DataSaver = true }, Intents.DataSaver(viewer, true).SetSettings);
        Assert.Equal(new Settings(), Intents.SaveLastScreen(viewer, false).SetSettings);
        Assert.Equal(
            new SetKeyboardPrefs { Machine = "nMac", Prefs = new KeyboardPrefs { SwapCommandControl = true, CapsLockSwitchesInput = true } },
            Intents.CapsLockSwitchesInput("nMac", keyboard, true).SetKeyboardPrefs);
        Assert.Equal(
            new SetKeyboardPrefs { Machine = "nMac", Prefs = new KeyboardPrefs() },
            Intents.SwapCommandControl("nMac", keyboard, false).SetKeyboardPrefs);
        Assert.True(host.RequireBiometric);
    }

    [Fact]
    public void A_toggle_without_current_settings_starts_from_the_defaults()
    {
        Assert.Equal(new HostSettings { LockOnEnd = true }, Intents.LockOnEnd(null, true).SetHostSettings);
        Assert.Equal(new Settings { SaveLastScreen = true }, Intents.SaveLastScreen(null, true).SetSettings);
        Assert.Equal(new KeyboardPrefs { SwapCommandControl = true }, Intents.SwapCommandControl("nMac", null, true).SetKeyboardPrefs.Prefs);
    }

    [Fact]
    public void A_notification_button_carries_its_intent_through_the_text_argument_unchanged()
    {
        var key = Google.Protobuf.ByteString.CopyFrom(Enumerable.Repeat((byte)7, 32).ToArray());
        var notice = new Notice
        {
            Title = "alice’s iPad wants to connect · 482 913",
            Id = "approval-07070707070707070707070707070707",
            Urgent = true,
            Actions =
            {
                new NoticeAction { Text = "Approve", Send = Intents.Decide(key, true) },
                new NoticeAction { Text = "Deny", Send = Intents.Decide(key, false) },
            },
        };

        Assert.Equal(
            notice.Actions.Select(action => action.Send),
            notice.Actions.Select(action => Intents.Decode(Intents.Encode(action.Send))));
    }

    [Fact]
    public void Session_flags_and_visibility_carry_their_values()
    {
        Assert.Equal(new SessionFlag { Session = 7, On = true }, Intents.FullKeyboard(7, true).SetFullKeyboard);
        Assert.Equal(new Visibility { AppActive = true, HomeVisible = false }, Intents.Visibility(true, false).Visibility);
    }
}
