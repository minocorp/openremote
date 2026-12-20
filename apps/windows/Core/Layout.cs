namespace OpenRemote.Core;

public readonly record struct CardGrid(int Columns, double ItemWidth, double ItemHeight)
{
    public static CardGrid Fit(double width, double minWidth, double maxWidth, double gap, double aspect, double caption)
    {
        var columns = Math.Max(1, (int)Math.Floor((Math.Max(width, 0) + gap) / (minWidth + gap)));
        var item = Math.Min(maxWidth, Math.Max(minWidth, (width - (gap * (columns - 1))) / columns));
        return new CardGrid(columns, item, (item / aspect) + caption);
    }
}

public sealed class PulseGate(TimeSpan minInterval)
{
    private ulong? last;
    private TimeSpan? shown;

    public bool Next(ulong pulse, TimeSpan now)
    {
        var changed = last is { } previous && previous != pulse;
        last = pulse;
        if (!changed || now - shown < minInterval)
        {
            return false;
        }
        shown = now;
        return true;
    }
}
