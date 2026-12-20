using System.Collections.ObjectModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using OpenRemote.App.Platform;
using OpenRemote.Core;
using OpenRemote.Core.Screens;
using Openremote.Ui.V1;
using Visibility = Microsoft.UI.Xaml.Visibility;

namespace OpenRemote.App.Views;

public sealed partial class HomePage : Page, IRendered
{
    private const double Caption = 32;
    private readonly CoreStore store;
    private readonly ICoreChannel core;
    private readonly ObservableCollection<Machine> cards = [];
    private readonly HashSet<Intent> endings = [];

    public HomePage(CoreStore store, ICoreChannel core)
    {
        this.store = store;
        this.core = core;
        InitializeComponent();
        Cards.ItemsSource = cards;
        WholeProblem.Requested += core.Send;
        Render();
    }

    public void Render()
    {
        var labels = store.Labels;
        var state = store.State;
        var home = store.Home;
        Heading.Text = labels.Label("home.title");
        AutomationProperties.SetName(AddButton, labels.Label("home.add"));
        ToolTipService.SetToolTip(AddButton, labels.Label("home.add"));
        EmptyText.Text = labels.Label("home.empty");
        HiddenHeading.Text = labels.Label("home.hidden");
        Install.Content = labels.Label("home.install");
        cards.Sync(state.Machines, machine => machine.Id);
        Cards.Visibility = Shown(home.Layout == HomeLayout.Grid);
        Empty.Visibility = Shown(home.Layout == HomeLayout.Empty);
        WholeProblem.Visibility = Shown(home.Layout == HomeLayout.Problem);
        WholeProblem.Show(home.Problem, labels);
        HiddenHeading.Visibility = Shown(state.HiddenMachines.Count > 0);
        HiddenList.Children.Clear();
        foreach (var hidden in state.HiddenMachines)
        {
            HiddenList.Children.Add(HiddenRow(hidden, null));
        }
        if (cards.Count == 1 && Cards.SelectedIndex < 0)
        {
            Cards.SelectedIndex = 0;
        }
        ShowEndings();
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private static Style NamedStyle(string key) => (Style)Application.Current.Resources[key];

    private Button HiddenRow(HiddenMachine hidden, FrameworkElement? anchor)
    {
        var text = new StackPanel { Spacing = 2 };
        text.Children.Add(new TextBlock { Text = hidden.Name, Style = NamedStyle("BodyStrongTextBlockStyle") });
        text.Children.Add(new TextBlock
        {
            Text = hidden.Reason,
            Style = NamedStyle("CaptionTextBlockStyle"),
            Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
        });
        var button = new Button { Content = text, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left };
        button.Click += (_, _) =>
        {
            AddMenu.Hide();
            Explain(anchor ?? button, Explanation.Of(hidden), null);
        };
        return button;
    }

    private void ShowEndings()
    {
        endings.IntersectWith(cards.Select(Ending.Of).OfType<Ending>().Select(ending => ending.Dismiss));
        foreach (var card in cards)
        {
            if (Ending.Of(card) is { } ending && !endings.Contains(ending.Dismiss) && Cards.ContainerFromItem(card) is FrameworkElement container)
            {
                endings.Add(ending.Dismiss);
                Explain(container, ending.Explanation, ending.Dismiss);
            }
        }
    }

    private void Explain(FrameworkElement anchor, Explanation explanation, Intent? onClose)
    {
        var panel = new ProblemPanel();
        panel.Show(explanation, store.Labels);
        var flyout = new Flyout { Content = panel, Placement = FlyoutPlacementMode.Bottom };
        panel.Requested += core.Send;
        panel.Done += flyout.Hide;
        if (onClose is not null)
        {
            flyout.Closed += (_, _) => core.Send(onClose);
        }
        flyout.ShowAt(anchor);
    }

    private void OnCardClick(object sender, ItemClickEventArgs args)
    {
        if (args.ClickedItem is not Machine machine)
        {
            return;
        }
        if (Explanation.Of(machine.Problem) is { } problem)
        {
            if (Cards.ContainerFromItem(machine) is FrameworkElement container)
            {
                Explain(container, problem, null);
            }
        }
        else if (machine.PrimaryAction is { } intent)
        {
            core.Send(intent);
        }
    }

    private void OnCardContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (args.OriginalSource is not FrameworkElement { DataContext: Machine machine } source)
        {
            return;
        }
        var labels = store.Labels;
        var menu = new MenuFlyout();
        menu.Items.Add(new MenuFlyoutItem { Text = machine.Card?.Status ?? "", IsEnabled = false });
        menu.Items.Add(new MenuFlyoutSeparator());
        AddChoice(menu, labels.Label("card.menu.view_only"), machine.Menu?.ViewOnly);
        AddChoice(menu, labels.Label("card.menu.forget_host_key"), machine.Menu?.ForgetHostKey);
        AddChoice(menu, labels.Label("card.menu.forget_machine"), machine.Menu?.ForgetMachine);
        if (args.TryGetPosition(source, out var point))
        {
            menu.ShowAt(source, point);
        }
        else
        {
            menu.ShowAt(source);
        }
        args.Handled = true;
    }

    private void AddChoice(MenuFlyout menu, string text, Intent? intent)
    {
        if (intent is null)
        {
            return;
        }
        var item = new MenuFlyoutItem { Text = text };
        item.Click += (_, _) => core.Send(intent);
        menu.Items.Add(item);
    }

    private void OnCardContainerChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        if (args.Item is Machine machine)
        {
            AutomationProperties.SetName(args.ItemContainer, machine.Card?.Label ?? machine.Name);
            AutomationProperties.SetHelpText(args.ItemContainer, store.Labels.Label("home.connect"));
        }
        if (args.InRecycleQueue || args.ItemContainer.Tag is not null)
        {
            return;
        }
        args.ItemContainer.Tag = this;
        args.ItemContainer.PointerEntered += (container, _) => Prefer(container);
        args.ItemContainer.GotFocus += (container, _) => Prefer(container);
        args.ItemContainer.PointerExited += (_, _) => core.Send(new Intent { FocusMachine = "" });
    }

    private void Prefer(object container)
    {
        if (container is GridViewItem { Content: Machine machine })
        {
            core.Send(new Intent { FocusMachine = machine.Id });
        }
    }

    private void OnCardsSizeChanged(object sender, SizeChangedEventArgs args)
    {
        if (Cards.ItemsPanelRoot is not ItemsWrapGrid panel)
        {
            return;
        }
        var gap = Tokens.Value("CardGap");
        var width = args.NewSize.Width - Cards.Padding.Left - Cards.Padding.Right;
        var grid = CardGrid.Fit(width, Tokens.Value("CardMinWidth"), Tokens.Value("CardMaxWidth"), gap, Tokens.Value("CardAspect"), Caption);
        panel.ItemWidth = grid.ItemWidth + gap;
        panel.ItemHeight = grid.ItemHeight + gap;
    }

    private void OnAddMenuOpening(object? sender, object args)
    {
        var labels = store.Labels;
        AddList.Children.Clear();
        if (store.State.HiddenMachines.Count > 0)
        {
            AddList.Children.Add(new TextBlock { Text = labels.Label("home.hidden"), Style = NamedStyle("BodyStrongTextBlockStyle") });
            foreach (var hidden in store.State.HiddenMachines)
            {
                AddList.Children.Add(HiddenRow(hidden, AddButton));
            }
            AddList.Children.Add(new Border { Height = 1, Background = (Brush)Application.Current.Resources["DividerStrokeColorDefaultBrush"] });
        }
        var install = new HyperlinkButton { Content = labels.Label("home.install") };
        install.Click += OnInstall;
        AddList.Children.Add(install);
    }

    private void OnInstall(object sender, RoutedEventArgs args)
    {
        AddMenu.Hide();
        core.Send(new Intent { OpenHelp = "home.install" });
    }
}
