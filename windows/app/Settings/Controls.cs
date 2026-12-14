using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Markup;
using System.Windows.Media;
using NexoBar.Core;
using Button = System.Windows.Controls.Button;
using Orientation = System.Windows.Controls.Orientation;

namespace NexoBar.Windows;

// Building blocks shared by the settings pages. Colours come from SettingsTheme; nothing here reads the Windows theme.
internal static class SettingsControls
{
    public static string DroppedText(int dropped) => (dropped == 1 ? "1 indicador ficou fora do Slot 1 na migração" : $"{dropped} indicadores ficaram fora do Slot 1 na migração")
        + $": o limite é de {WidgetLimits.MaxItemsPerSlot} por slot.";
    private const string Ns = "xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\"";
    private static readonly Lazy<ControlTemplate> SwitchTemplate = new(() => (ControlTemplate)XamlReader.Parse(
        $"<ControlTemplate {Ns} TargetType=\"ToggleButton\"><Grid Background=\"Transparent\" Width=\"40\" Height=\"20\" SnapsToDevicePixels=\"True\">" +
        "<Border x:Name=\"Track\" CornerRadius=\"10\" BorderThickness=\"1\" BorderBrush=\"#9A9A9A\" Background=\"Transparent\"/>" +
        "<Ellipse x:Name=\"Thumb\" Width=\"12\" Height=\"12\" Fill=\"#8A8A8A\" HorizontalAlignment=\"Left\" Margin=\"4,0,0,0\"/></Grid>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsChecked\" Value=\"True\">" +
        "<Setter TargetName=\"Track\" Property=\"Background\" Value=\"#4CC9D6\"/><Setter TargetName=\"Track\" Property=\"BorderBrush\" Value=\"#4CC9D6\"/>" +
        "<Setter TargetName=\"Thumb\" Property=\"Fill\" Value=\"#04262A\"/><Setter TargetName=\"Thumb\" Property=\"HorizontalAlignment\" Value=\"Right\"/>" +
        "<Setter TargetName=\"Thumb\" Property=\"Margin\" Value=\"0,0,4,0\"/></Trigger>" +
        "<Trigger Property=\"IsKeyboardFocused\" Value=\"True\"><Setter TargetName=\"Track\" Property=\"BorderThickness\" Value=\"2\"/></Trigger>" +
        "</ControlTemplate.Triggers></ControlTemplate>"));
    private static readonly Lazy<ControlTemplate> SegmentTemplate = new(() => (ControlTemplate)XamlReader.Parse(
        $"<ControlTemplate {Ns} TargetType=\"ToggleButton\"><Border x:Name=\"Bd\" CornerRadius=\"3\" BorderThickness=\"0,0,0,2\" BorderBrush=\"Transparent\" Background=\"Transparent\" Padding=\"{{TemplateBinding Padding}}\">" +
        "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/></Border>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsChecked\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#304CC9D6\"/>" +
        "<Setter TargetName=\"Bd\" Property=\"BorderBrush\" Value=\"#4CC9D6\"/></Trigger>" +
        "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#20808080\"/></Trigger>" +
        "<Trigger Property=\"IsKeyboardFocused\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"BorderBrush\" Value=\"#4CC9D6\"/></Trigger>" +
        "</ControlTemplate.Triggers></ControlTemplate>"));

    private static readonly Lazy<ControlTemplate> PrimaryTemplate = new(() => (ControlTemplate)XamlReader.Parse(
        $"<ControlTemplate {Ns} TargetType=\"Button\"><Border x:Name=\"Bd\" CornerRadius=\"4\" BorderThickness=\"1\" BorderBrush=\"#4CC9D6\" Background=\"#4CC9D6\" Padding=\"{{TemplateBinding Padding}}\">" +
        "<ContentPresenter HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\"/></Border>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#5FD5E1\"/></Trigger>" +
        "<Trigger Property=\"IsPressed\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#3BB5C2\"/></Trigger>" +
        "<Trigger Property=\"IsKeyboardFocused\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"BorderBrush\" Value=\"#FFFFFF\"/></Trigger>" +
        "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter TargetName=\"Bd\" Property=\"Opacity\" Value=\"0.5\"/></Trigger>" +
        "</ControlTemplate.Triggers></ControlTemplate>"));

    // The Fluent slider takes the Windows accent whatever the resources say; this one is drawn with the window accent.
    private static readonly Lazy<ControlTemplate> SliderTemplate = new(() => (ControlTemplate)XamlReader.Parse(
        $"<ControlTemplate {Ns} TargetType=\"Slider\"><Grid Height=\"24\" Background=\"Transparent\" SnapsToDevicePixels=\"True\">" +
        "<Border Height=\"4\" CornerRadius=\"2\" Background=\"#6A6A6A\" VerticalAlignment=\"Center\"/>" +
        "<Border x:Name=\"Fill\" Height=\"4\" CornerRadius=\"2\" Background=\"#4CC9D6\" HorizontalAlignment=\"Left\" VerticalAlignment=\"Center\" Width=\"0\"/>" +
        "<Track x:Name=\"PART_Track\"><Track.DecreaseRepeatButton><RepeatButton Command=\"Slider.DecreaseLarge\" Focusable=\"False\" IsTabStop=\"False\"><RepeatButton.Template>" +
        "<ControlTemplate TargetType=\"RepeatButton\"><Border Background=\"Transparent\" Height=\"24\"/></ControlTemplate></RepeatButton.Template></RepeatButton></Track.DecreaseRepeatButton>" +
        "<Track.IncreaseRepeatButton><RepeatButton Command=\"Slider.IncreaseLarge\" Focusable=\"False\" IsTabStop=\"False\"><RepeatButton.Template>" +
        "<ControlTemplate TargetType=\"RepeatButton\"><Border Background=\"Transparent\" Height=\"24\"/></ControlTemplate></RepeatButton.Template></RepeatButton></Track.IncreaseRepeatButton>" +
        "<Track.Thumb><Thumb Focusable=\"False\" Width=\"18\" Height=\"18\"><Thumb.Template><ControlTemplate TargetType=\"Thumb\"><Ellipse x:Name=\"Dot\" Fill=\"#4CC9D6\" Stroke=\"#202020\" StrokeThickness=\"3\"/>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"Dot\" Property=\"Fill\" Value=\"#5FD5E1\"/></Trigger></ControlTemplate.Triggers></ControlTemplate></Thumb.Template></Thumb></Track.Thumb></Track>" +
        "<Border x:Name=\"Focus\" Visibility=\"Collapsed\" BorderBrush=\"#4CC9D6\" BorderThickness=\"1\" CornerRadius=\"4\" IsHitTestVisible=\"False\"/></Grid>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsKeyboardFocused\" Value=\"True\"><Setter TargetName=\"Focus\" Property=\"Visibility\" Value=\"Visible\"/></Trigger>" +
        "<Trigger Property=\"IsEnabled\" Value=\"False\"><Setter Property=\"Opacity\" Value=\"0.45\"/></Trigger></ControlTemplate.Triggers></ControlTemplate>"));
    public static Slider AccentSlider(Slider slider)
    {
        slider.Template = SliderTemplate.Value;
        // The filled part is a plain bar sized from the value (the thumb is 18 px wide, so its centre runs from 9 px to width - 9 px).
        void Fill()
        {
            if (slider.Template.FindName("Fill", slider) is not Border fill || slider.Maximum <= slider.Minimum) return;
            double ratio = Math.Clamp((slider.Value - slider.Minimum) / (slider.Maximum - slider.Minimum), 0, 1);
            fill.Width = Math.Max(0, 9 + ratio * Math.Max(0, slider.ActualWidth - 18));
        }
        slider.ValueChanged += (_, _) => Fill(); slider.SizeChanged += (_, _) => Fill(); slider.Loaded += (_, _) => { slider.ApplyTemplate(); Fill(); };
        return slider;
    }

    public static TextBlock PageTitle(string text, string? subtitle, Panel into)
    {
        var title = new TextBlock { Text = text, FontSize = 26, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 0, 0, 4) };
        into.Children.Add(title);
        if (subtitle is not null) into.Children.Add(new TextBlock { Text = subtitle, Foreground = SettingsTheme.Muted, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 16) });
        return title;
    }
    public static TextBlock Section(string text) => new() { Text = text, FontSize = 14, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 20, 0, 8) };
    public static TextBlock Note(string text, bool warn = false) => new() { Text = text, FontSize = 12, TextWrapping = TextWrapping.Wrap,
        Foreground = warn ? SettingsTheme.Warn : SettingsTheme.Muted, Margin = new Thickness(0, 4, 0, 4) };

    // A rounded card with a content area; the base of rows, slot cards and tiles.
    public static Border Card(UIElement content, Thickness? padding = null) => new()
    {
        Background = SettingsTheme.Card, BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1),
        CornerRadius = new CornerRadius(6), Padding = padding ?? new Thickness(16, 12, 16, 12), Margin = new Thickness(0, 0, 0, 3), Child = content,
    };

    // Settings row in the Windows 11 style: glyph, title with description, control on the right.
    public static Border Row(string title, string? description, UIElement? control, string? glyph = null)
    {
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = glyph is null ? new GridLength(0) : new GridLength(36) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (glyph is not null) grid.Children.Add(new TextBlock { Text = glyph, FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"), FontSize = 16,
            VerticalAlignment = VerticalAlignment.Center, Foreground = SettingsTheme.Accent });
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(new TextBlock { Text = title, TextWrapping = TextWrapping.Wrap });
        if (description is not null) text.Children.Add(new TextBlock { Text = description, FontSize = 12, Foreground = SettingsTheme.Muted, TextWrapping = TextWrapping.Wrap });
        Grid.SetColumn(text, 1); grid.Children.Add(text);
        if (control is not null)
        {
            if (control is FrameworkElement element) { element.VerticalAlignment = VerticalAlignment.Center; element.Margin = new Thickness(14, 0, 0, 0); }
            Grid.SetColumn(control, 2); grid.Children.Add(control);
        }
        var card = Card(grid);
        // Clicking the label of a switch row flips the switch, as in the Windows settings.
        if (control is ToggleButton toggle) card.MouseLeftButtonUp += (_, e) => { if (!e.Handled) toggle.IsChecked = toggle.IsChecked != true; };
        return card;
    }

    public static ToggleButton Switch(bool value, Action<bool> changed, string automationName)
    {
        var toggle = new ToggleButton { IsChecked = value, Template = SwitchTemplate.Value, Focusable = true, Cursor = System.Windows.Input.Cursors.Hand };
        AutomationProperties.SetName(toggle, automationName);
        toggle.Checked += (_, _) => changed(true); toggle.Unchecked += (_, _) => changed(false);
        return toggle;
    }

    // One choice among a few (Linhas: 1 | 2). tag identifies the option; changed is not called for the initial value.
    public static FrameworkElement Segmented(IReadOnlyList<(string Text, string Tag)> options, string selected, Action<string> changed, string automationName)
    {
        var strip = new StackPanel { Orientation = Orientation.Horizontal };
        var buttons = new List<(ToggleButton Button, string Tag)>();
        foreach (var (text, tag) in options)
        {
            var button = new ToggleButton { Content = text, Template = SegmentTemplate.Value, Padding = new Thickness(11, 4, 11, 4), IsChecked = tag == selected,
                Cursor = System.Windows.Input.Cursors.Hand, Margin = new Thickness(1, 0, 1, 0) };
            AutomationProperties.SetName(button, automationName + ": " + text);
            button.Click += (_, _) =>
            {
                foreach (var other in buttons) other.Button.IsChecked = other.Tag == tag;
                changed(tag);
            };
            buttons.Add((button, tag)); strip.Children.Add(button);
        }
        return new Border { Background = Brushes.Transparent, BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(5),
            Padding = new Thickness(2), Child = strip, HorizontalAlignment = HorizontalAlignment.Left };
    }

    // Base chip: a rounded pill with a coloured glyph disc, a name and an optional small count. Focusable for keyboard use;
    // the editor pages add drag, Enter and Delete on top of it.
    public static Border Chip(string text, string glyphText, Color glyphColor, string? count = null, bool dimmed = false, bool compact = false)
    {
        double disc = compact ? 14 : 18;
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        var mark = new Border { Width = disc, Height = disc, CornerRadius = new CornerRadius(disc / 2), Background = new SolidColorBrush(glyphColor), Margin = new Thickness(0, 0, compact ? 4 : 6, 0),
            Child = new TextBlock { Text = glyphText, FontSize = compact ? 7.5 : 9, FontWeight = FontWeights.Bold, Foreground = Brushes.Black, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center } };
        row.Children.Add(mark);
        row.Children.Add(new TextBlock { Text = text, FontSize = compact ? 11 : 12, VerticalAlignment = VerticalAlignment.Center, TextDecorations = dimmed ? TextDecorations.Strikethrough : null });
        if (count is not null) row.Children.Add(new TextBlock { Text = count, FontSize = 10, Foreground = SettingsTheme.Muted, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(6, 0, 0, 0) });
        var chip = new ChipBorder { Background = new SolidColorBrush(Color.FromArgb(0x30, 128, 128, 128)), BorderBrush = SettingsTheme.CardBorder, BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(14), Padding = compact ? new Thickness(3, 2, 7, 2) : new Thickness(4, 3, 10, 3), Margin = compact ? new Thickness(0, 0, 4, 0) : new Thickness(0, 0, 6, 6), Child = row, Focusable = true,
            Opacity = dimmed ? .5 : 1, Cursor = System.Windows.Input.Cursors.Hand, HorizontalAlignment = HorizontalAlignment.Left };
        AutomationProperties.SetName(chip, text + (count is null ? "" : ", " + count));
        chip.GotKeyboardFocus += (_, _) => chip.BorderBrush = SettingsTheme.Accent;
        chip.LostKeyboardFocus += (_, _) => chip.BorderBrush = SettingsTheme.CardBorder;
        return chip;
    }

    // A small state or option label. tone: null = neutral, "ok" green, "warn" amber, "accent" accent colour. The TextBlock is returned so a page can change the text later.
    public static Border Pill(string text, string? tone, out TextBlock label)
    {
        Brush color = tone switch { "ok" => Frozen(Color.FromRgb(0x6C, 0xCB, 0x5F)), "warn" => SettingsTheme.Warn, "accent" => SettingsTheme.Accent, _ => SettingsTheme.Muted };
        label = new TextBlock { Text = text, FontSize = 11, Foreground = color, VerticalAlignment = VerticalAlignment.Center };
        return new Border { BorderBrush = tone is null ? SettingsTheme.CardBorder : color, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(10), Padding = new Thickness(8, 1, 8, 2),
            Margin = new Thickness(0, 0, 6, 4), Child = label, HorizontalAlignment = HorizontalAlignment.Left };
    }
    public static Border Pill(string text, string? tone = null) => Pill(text, tone, out _);

    // A selectable pill (Temperatura, Espaço livre...): on = accent border and text; click flips it.
    public static ToggleButton OptionPill(string text, bool value, Action<bool> changed, string automationName)
    {
        var button = new ToggleButton { Content = text, IsChecked = value, Template = OptionTemplate.Value, Padding = new Thickness(9, 2, 9, 3), Margin = new Thickness(0, 2, 6, 2),
            FontSize = 11, Cursor = System.Windows.Input.Cursors.Hand };
        AutomationProperties.SetName(button, automationName);
        button.Checked += (_, _) => changed(true); button.Unchecked += (_, _) => changed(false);
        return button;
    }
    private static readonly Lazy<ControlTemplate> OptionTemplate = new(() => (ControlTemplate)XamlReader.Parse(
        $"<ControlTemplate {Ns} TargetType=\"ToggleButton\"><Border x:Name=\"Bd\" CornerRadius=\"10\" BorderThickness=\"1\" BorderBrush=\"#4A4A4A\" Background=\"Transparent\" Padding=\"{{TemplateBinding Padding}}\">" +
        "<ContentPresenter x:Name=\"Cp\" HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" TextElement.Foreground=\"#A8A8A8\"/></Border>" +
        "<ControlTemplate.Triggers><Trigger Property=\"IsChecked\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"BorderBrush\" Value=\"#4CC9D6\"/><Setter TargetName=\"Bd\" Property=\"Background\" Value=\"#264CC9D6\"/>" +
        "<Setter TargetName=\"Cp\" Property=\"TextElement.Foreground\" Value=\"#4CC9D6\"/></Trigger>" +
        "<Trigger Property=\"IsMouseOver\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"BorderBrush\" Value=\"#8A8A8A\"/></Trigger>" +
        "<Trigger Property=\"IsKeyboardFocused\" Value=\"True\"><Setter TargetName=\"Bd\" Property=\"BorderThickness\" Value=\"2\"/></Trigger>" +
        "</ControlTemplate.Triggers></ControlTemplate>"));

    // A text box with a hint while it is empty. The returned element holds the box; keep using the box for text and automation.
    public static Grid WithPlaceholder(System.Windows.Controls.TextBox box, string hint)
    {
        var grid = new Grid();
        var text = new TextBlock { Text = hint, Foreground = SettingsTheme.Muted, IsHitTestVisible = false, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(11, 0, 0, 0),
            Visibility = box.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed };
        box.TextChanged += (_, _) => text.Visibility = box.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
        grid.Children.Add(box); grid.Children.Add(text);
        return grid;
    }
    private static Brush Frozen(Color color) { var brush = new SolidColorBrush(color); brush.Freeze(); return brush; }

    public static Button Primary(FrameworkElement owner, string text, Action click)
    {
        var button = new Button { Content = text, Padding = new Thickness(18, 6, 18, 6), MinWidth = 88 };
        // One accent: the button does not take the Windows accent from the Fluent style.
        button.Template = PrimaryTemplate.Value; button.Foreground = SettingsTheme.OnAccent; button.FontWeight = FontWeights.SemiBold; button.Cursor = System.Windows.Input.Cursors.Hand;
        button.Click += (_, _) => click();
        return button;
    }
}

// A plain Border has no UI Automation peer, so its AutomationProperties.Name never reaches screen readers.
internal sealed class ChipBorder : Border
{
    protected override System.Windows.Automation.Peers.AutomationPeer OnCreateAutomationPeer() => new ChipPeer(this);
    private sealed class ChipPeer(ChipBorder owner) : System.Windows.Automation.Peers.FrameworkElementAutomationPeer(owner)
    {
        protected override System.Windows.Automation.Peers.AutomationControlType GetAutomationControlTypeCore() => System.Windows.Automation.Peers.AutomationControlType.Button;
        protected override string GetClassNameCore() => "IndicatorChip";
        protected override bool IsControlElementCore() => true;
    }
}
