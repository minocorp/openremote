using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using OpenRemote.Core;
using Openremote.Ui.V1;
using Visibility = Microsoft.UI.Xaml.Visibility;

namespace OpenRemote.App.Views;

public sealed partial class SetupPage : Page, IRendered
{
    private readonly CoreStore store;
    private readonly ICoreChannel core;

    public SetupPage(CoreStore store, ICoreChannel core)
    {
        this.store = store;
        this.core = core;
        InitializeComponent();
        Render();
    }

    public event Action? Finished;

    public void Render()
    {
        var labels = store.Labels;
        var state = store.State;
        Question.Text = labels.Label("onboarding.ask");
        Enable.Content = labels.Label("onboarding.enable");
        Later.Content = labels.Label("onboarding.later");
        Finish.Content = labels.Label("onboarding.done");
        Ask.Visibility = state.Setup?.AskHosting == true ? Visibility.Visible : Visibility.Collapsed;
        Readiness.Text = state.Hosting?.Readiness ?? "";
        Steps.Children.Clear();
        foreach (var step in (IEnumerable<SetupItem>?)state.Setup?.Steps ?? [])
        {
            Steps.Children.Add(StepRows.Build(step, labels, core));
        }
    }

    private void OnEnable(object sender, RoutedEventArgs args) => core.Send(new Intent { AnswerHostQuestion = true });

    private void OnLater(object sender, RoutedEventArgs args)
    {
        core.Send(new Intent { AnswerHostQuestion = false });
        Finished?.Invoke();
    }

    private void OnFinish(object sender, RoutedEventArgs args) => Finished?.Invoke();
}
