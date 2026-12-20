using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenRemote.Core;
using Openremote.Ui.V1;

namespace OpenRemote.App.Views;

internal static class StepRows
{
    public static FrameworkElement Build(SetupItem step, Labels labels, ICoreChannel core)
    {
        var row = new Grid { ColumnSpacing = 12 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var mark = new FontIcon { Glyph = step.Done ? "\uE73E" : "\uE91F", VerticalAlignment = VerticalAlignment.Top };
        var text = new StackPanel { Spacing = 2 };
        text.Children.Add(new TextBlock { Text = step.Title, Style = Style("BodyStrongTextBlockStyle") });
        text.Children.Add(new TextBlock { Text = step.Sentence, TextWrapping = TextWrapping.Wrap });
        if (step.Warning)
        {
            text.Children.Add(new TextBlock { Text = labels.Label("onboarding.warning"), Style = Style("CaptionTextBlockStyle") });
        }
        Grid.SetColumn(text, 1);
        row.Children.Add(mark);
        row.Children.Add(text);
        if (step.Done)
        {
            var granted = new TextBlock { Text = labels.Label("settings.permission_granted"), VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(granted, 2);
            row.Children.Add(granted);
        }
        else if (step.Action is { } intent)
        {
            var button = new Button { Content = step.Button, VerticalAlignment = VerticalAlignment.Center };
            button.Click += (_, _) => core.Send(intent);
            Grid.SetColumn(button, 2);
            row.Children.Add(button);
        }
        return row;
    }

    private static Style Style(string key) => (Style)Application.Current.Resources[key];
}
