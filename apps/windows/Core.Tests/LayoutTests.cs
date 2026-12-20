namespace OpenRemote.Core.Tests;

public sealed class LayoutTests
{
    [Theory]
    [InlineData(100, 1, 220, 162.5)]
    [InlineData(220, 1, 220, 162.5)]
    [InlineData(463, 1, 420, 287.5)]
    [InlineData(464, 2, 220, 162.5)]
    [InlineData(1000, 4, 232, 170)]
    public void Columns_fill_the_width_with_cards_between_the_minimum_and_maximum(
        double width,
        int columns,
        double itemWidth,
        double itemHeight)
    {
        Assert.Equal(new CardGrid(columns, itemWidth, itemHeight), CardGrid.Fit(width, 220, 420, 24, 1.6, 25));
    }

    [Fact]
    public void A_pulse_plays_when_the_count_changes_but_not_faster_than_the_interval()
    {
        var gate = new PulseGate(TimeSpan.FromMilliseconds(800));

        Assert.False(gate.Next(5, TimeSpan.FromSeconds(0)));
        Assert.False(gate.Next(5, TimeSpan.FromSeconds(1)));
        Assert.True(gate.Next(6, TimeSpan.FromSeconds(2)));
        Assert.False(gate.Next(7, TimeSpan.FromMilliseconds(2500)));
        Assert.True(gate.Next(8, TimeSpan.FromMilliseconds(2900)));
        Assert.False(gate.Next(8, TimeSpan.FromSeconds(10)));
    }
}
