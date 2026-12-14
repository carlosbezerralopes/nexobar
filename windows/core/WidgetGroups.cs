namespace NexoBar.Core;

public enum WidgetGroup { All, Hardware, Ai }

// One MSIX, three catalog widgets. Each widget process learns its group from the host pipe name (widbar.<pluginId>.<hash>)
// and shows only its indicators; order and visibility still come from the NexoBar options.
public static class WidgetGroups
{
    public const string AllId = "com.nexobar.indicators", HardwareId = "com.nexobar.hardware", AiId = "com.nexobar.ai";
    public const int ColumnWidth = WidgetLimits.ColumnWidth;
    public static string PluginId(WidgetGroup group) => group switch { WidgetGroup.Hardware => HardwareId, WidgetGroup.Ai => AiId, _ => AllId };
    public static WidgetGroup FromPluginId(string? id) => id switch { HardwareId => WidgetGroup.Hardware, AiId => WidgetGroup.Ai, _ => WidgetGroup.All };
    // "--widbar-pipe=widbar.com.nexobar.ai.<hash>": the plugin id sits between the "widbar." prefix and the last dot.
    public static WidgetGroup FromCommandLine(IEnumerable<string>? arguments)
    {
        const string prefix = "--widbar-pipe=widbar.";
        string? pipe = arguments?.FirstOrDefault(a => a.StartsWith(prefix, StringComparison.Ordinal));
        if (pipe is null) return WidgetGroup.All;
        string rest = pipe[prefix.Length..]; int dot = rest.LastIndexOf('.');
        return dot > 0 ? FromPluginId(rest[..dot]) : WidgetGroup.All;
    }
    // Catalog item -> factory slot (Slot 1 · Slot 2 · Slot 3); the instance may choose another one.
    public static string DefaultSlot(WidgetGroup group) => group switch { WidgetGroup.Hardware => "2", WidgetGroup.Ai => "3", _ => "1" };
    public static string ResolveSlot(WidgetGroup group, string? instanceSlot) => instanceSlot is "1" or "2" or "3" ? instanceSlot : DefaultSlot(group);
    // The instance's own width wins; otherwise the slot's width. Always inside the NexoBar limits.
    public static int EffectiveWidth(int? instanceOverride, int slotWidth) =>
        Math.Clamp(instanceOverride ?? slotWidth, WidgetLimits.MinWidth, WidgetLimits.MaxWidth);
    // Agents and quota sources belong to IA; everything else (CPU, GPU, RAM, disks, future sensors) is hardware.
    public static bool Contains(WidgetGroup group, string id) => group switch
    {
        WidgetGroup.Ai => Preferences.IsProvider(id),
        WidgetGroup.Hardware => !Preferences.IsProvider(id),
        _ => true
    };
    public static DisplaySnapshot? Filter(DisplaySnapshot? snapshot, WidgetGroup group)
    {
        if (snapshot is null || group == WidgetGroup.All) return snapshot;
        var indicators = snapshot.Indicators.Where(i => Contains(group, i.Id)).ToArray();
        var options = snapshot.WidgetOptions;
        var kept = (options.Placements ?? []).Where(p => Contains(group, p.Id)).ToArray();
        // Rows are compacted: an agents-only widget starts at its first row, not at an empty one.
        var rows = kept.Select(p => p.Row).Distinct().Order().ToArray();
        var placements = kept.Select(p => p with { Row = Array.IndexOf(rows, p.Row) }).ToArray();
        // Everything that fits goes on one page; paging only starts when it does not.
        options = options with { Placements = placements, ItemsPerPage = Math.Clamp(Math.Max(options.ItemsPerPage, indicators.Length), 1, 8) };
        return snapshot with { Indicators = indicators, WidgetOptions = options };
    }
    // Default width of a group widget: as many 150 px columns as its widest row, never above the NexoBar width.
    public static int DefaultWidth(DisplaySnapshot? filtered, WidgetGroup group)
    {
        int limit = Math.Clamp(filtered?.WidgetOptions.Width ?? WidgetLimits.MaxWidth, WidgetLimits.MinWidth, WidgetLimits.MaxWidth);
        if (group == WidgetGroup.All || filtered is null) return limit;
        var placed = filtered.WidgetOptions.Placements ?? [];
        int columns = placed.Count > 0 ? placed.GroupBy(p => p.Row).Max(g => g.Count()) : Math.Min(filtered.Indicators.Count, 4);
        return Math.Clamp(Math.Max(columns, 1) * ColumnWidth, WidgetLimits.ColumnWidth, limit);
    }
}
