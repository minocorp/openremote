using System.Collections.ObjectModel;
using System.Collections.Specialized;

namespace OpenRemote.Core.Tests;

public sealed class CollectionSyncTests
{
    [Theory]
    [InlineData("", "a1 b1", "add a1,add b1")]
    [InlineData("a1 b1", "a1 b1", "")]
    [InlineData("a1 b1", "a2 b1", "replace a2")]
    [InlineData("a1 b1", "b1 a1", "move b1")]
    [InlineData("a1 b1 c1", "a1 c1", "move c1,remove b1")]
    [InlineData("a1 b1", "a1 x1 b1", "add x1")]
    public void Syncing_changes_only_what_differs(string before, string after, string changes)
    {
        var target = new ObservableCollection<string>(Items(before));
        var seen = new List<string>();
        target.CollectionChanged += (_, change) => seen.Add(Describe(change));

        target.Sync(Items(after), item => item[0]);

        Assert.Equal(Items(after), target);
        Assert.Equal(changes, string.Join(',', seen));
    }

    private static string[] Items(string text) => text.Split(' ', StringSplitOptions.RemoveEmptyEntries);

    private static string Describe(NotifyCollectionChangedEventArgs change) =>
        change.Action switch
        {
            NotifyCollectionChangedAction.Add => $"add {change.NewItems?[0]}",
            NotifyCollectionChangedAction.Remove => $"remove {change.OldItems?[0]}",
            NotifyCollectionChangedAction.Replace => $"replace {change.NewItems?[0]}",
            NotifyCollectionChangedAction.Move => $"move {change.NewItems?[0]}",
            _ => change.Action.ToString(),
        };
}
