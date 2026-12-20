using Openremote.Ui.V1;

namespace OpenRemote.Core.Screens;

public sealed record SessionScreen(SessionView View)
{
    public Explanation? Notice => Explanation.Of(View.Notice);

    public string? Thumbnail => View.ThumbnailPath.Length > 0 ? View.ThumbnailPath : null;

    public IReadOnlyList<string> Refusals => [.. View.Transfers.Select(transfer => transfer.Title).Where(title => title.Length > 0)];

    public bool TakesInput => View.Capture != InputCapture.Unspecified;

    public bool GrabsKeyboard => View.Capture == InputCapture.FullKeyboard;
}
