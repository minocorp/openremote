using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenRemote.Core;
using Openremote.Ui.V1;

namespace OpenRemote.App.Views;

internal sealed class GuidePage : Page, IRendered
{
    private readonly CoreStore store;
    private readonly StackPanel steps = new() { Padding = new Thickness(32), Spacing = 16 };

    public GuidePage(CoreStore store)
    {
        this.store = store;
        Content = new ScrollViewer { Content = steps };
        Render();
    }

    public void Render()
    {
        steps.Children.Clear();
        if (store.State.Guide is not { } guide)
        {
            return;
        }
        steps.Children.Add(new TextBlock
        {
            Text = guide.Title,
            Style = Themed("SubtitleTextBlockStyle"),
            TextWrapping = TextWrapping.Wrap,
        });
        foreach (var (index, text) in guide.Steps.Index())
        {
            steps.Children.Add(Step(index + 1, text));
        }
    }

    private static Grid Step(int number, string text)
    {
        var row = new Grid { ColumnSpacing = 12 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var words = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        Grid.SetColumn(words, 1);
        row.Children.Add(new TextBlock { Text = $"{number}", Style = Themed("BodyStrongTextBlockStyle") });
        row.Children.Add(words);
        return row;
    }

    private static Style Themed(string key) => (Style)Application.Current.Resources[key];
}
