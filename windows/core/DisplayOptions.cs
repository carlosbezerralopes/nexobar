namespace NexoBar.Core;

public sealed record WidgetPlacement(string Id, int Row, int Order);
public sealed record WidgetCell<T>(T Item, int Row, int Column);

// Presentation switches are independent; collection belongs to the application, never to a display.
public sealed class DisplayOptions
{
    public bool BarEnabled { get; set; } = true;
    public bool BarReserveSpace { get; set; }
    public double BarOpacity { get; set; } = .75;
    public bool TrayEnabled { get; set; }
    public bool WidgetEnabled { get; set; }
    public int WidgetItemsPerPage { get; set; } = 8;
    public string WidgetLayout { get; set; } = "customRows";
    public int WidgetRotationSeconds { get; set; } = 5;
    public bool WidgetRotate { get; set; } = false;
    public int WidgetWidth { get; set; } = 600;
    public int WidgetRowGap { get; set; } = 4;
    public string WidgetAlignment { get; set; } = "left";
    public bool WidgetPauseOnHover { get; set; } = true;
    // Default layout by indicator type, never by device id: row 1 CPU · GPU · RAM · SSD, row 2 Claude · Antigravity · Kiro · Codex.
    // GPUs and disks are placed when discovered (see EnsurePlacements); until then only the types below exist.
    public List<WidgetPlacement> WidgetPlacements { get; set; } = DefaultPlacements();
    // Slots replace the global layout (rotation no longer exists). null = profile not migrated yet; the old fields above stay for older versions.
    public List<WidgetSlot>? WidgetSlots { get; set; }
    // Indicator ids the slots already saw: an id missing here is new and may be added by a slot's AutoAdd.
    public List<string> WidgetKnownIds { get; set; } = [];
    // Indicators left out of Slot 1 by the migration (more than 12); the overview shows the notice until the person dismisses it.
    public int WidgetMigrationDropped { get; set; }
    // When the profile was migrated to slots; the overview shows the notice until the person dismisses it (null = nothing to tell).
    public DateTimeOffset? WidgetMigratedAt { get; set; }
    public static List<WidgetPlacement> DefaultPlacements() => [new("cpu", 0, 0), new("memory", 0, 1),
        new("claude", 1, 0), new("antigravity", 1, 1), new("kiro", 1, 2), new("codex", 1, 3)];
    public void Normalize()
    {
        BarOpacity = double.IsFinite(BarOpacity) ? Math.Clamp(BarOpacity, .1, 1) : .75;
        WidgetItemsPerPage = Math.Clamp(WidgetItemsPerPage, 1, 8);
        WidgetLayout = WidgetPaging.NormalizeLayout(WidgetLayout);
        WidgetRotationSeconds = Math.Clamp(WidgetRotationSeconds, 2, 60);
        WidgetWidth = Math.Clamp(WidgetWidth, WidgetLimits.MinWidth, WidgetLimits.MaxWidth);
        WidgetRowGap = Math.Clamp(WidgetRowGap, 0, 12);
        WidgetAlignment = WidgetPaging.NormalizeAlignment(WidgetAlignment);
        WidgetPlacements = WidgetPaging.NormalizePlacements(WidgetPlacements).ToList();
        if (WidgetSlots is not null) WidgetSlots = WidgetSlotOps.Normalize(WidgetSlots);
        WidgetKnownIds = WidgetSlotOps.NormalizeKnownIds(WidgetKnownIds);
        WidgetMigrationDropped = Math.Clamp(WidgetMigrationDropped, 0, 128);
    }

    public void UseCustomLayout(IReadOnlyList<string> ids)
    {
        Normalize();
        if (WidgetPlacements.Count == 0)
            WidgetPlacements = ids.Select((id, index) => new WidgetPlacement(id,
                WidgetPaging.Cell(index % WidgetItemsPerPage, ids.Count, WidgetLayout).Row, index)).ToList();
        WidgetLayout = "customRows";
        EnsurePlacements(ids);
    }
    public void EnsurePlacements(IReadOnlyList<string> ids)
    {
        Normalize();
        foreach (string id in ids)
        {
            if (WidgetPlacements.Any(x => x.Id == id)) continue;
            // GPUs join the hardware row before RAM, disks and anything else go to the end of the first row goes to the end of the first row.
            var memory = WidgetPlacements.FirstOrDefault(x => x.Id == "memory" && x.Row == 0);
            if (id.StartsWith("gpu:", StringComparison.Ordinal) && memory is not null)
            {
                WidgetPlacements = WidgetPlacements.Select(x => x.Row == 0 && x.Order >= memory.Order ? x with { Order = x.Order + 1 } : x).ToList();
                WidgetPlacements.Add(new(id, 0, memory.Order));
            }
            else if (id.StartsWith("claude:", StringComparison.Ordinal) && WidgetPlacements.Where(x => ClaudeSources.IsClaudeId(x.Id)).MaxBy(x => (x.Row, x.Order)) is { } last)
            {
                WidgetPlacements = WidgetPlacements.Select(x => x.Row == last.Row && x.Order > last.Order ? x with { Order = x.Order + 1 } : x).ToList();
                WidgetPlacements.Add(new(id, last.Row, last.Order + 1));
            }
            else WidgetPlacements.Add(new(id, 0, WidgetPlacements.Where(x => x.Row == 0).Select(x => x.Order + 1).DefaultIfEmpty(0).Max()));
        }
        Normalize();
    }
    // Hardware row: CPU · devices (GPU, SSD) · RAM; agents row: Claude · Codex · Kiro.
    public void UseHardwareAgentsPreset(IReadOnlyList<string>? devices = null)
    {
        Normalize();
        string[] hardware = ["cpu", .. devices ?? [], "memory"], agents = ["claude", "codex", "kiro"];
        var preset = hardware.Select((id, i) => new WidgetPlacement(id, 0, i)).Concat(agents.Select((id, i) => new WidgetPlacement(id, 1, i))).ToList();
        preset.AddRange(WidgetPlacements.Where(x => !hardware.Contains(x.Id) && !agents.Contains(x.Id)).Select(x => x with { Order = x.Order + 8 }));
        WidgetPlacements = preset; WidgetItemsPerPage = Math.Min(8, hardware.Length + agents.Length); WidgetLayout = "customRows"; Normalize();
    }
    public void MoveWidget(string id, int direction, IReadOnlyList<string> enabledIds)
    {
        EnsurePlacements(enabledIds);
        var item = WidgetPlacements.FirstOrDefault(x => x.Id == id);
        if (item is null) return;
        var row = WidgetPlacements.Where(x => x.Row == item.Row && enabledIds.Contains(x.Id)).ToArray();
        int index = Array.FindIndex(row, x => x.Id == id), to = index + Math.Sign(direction);
        if (to < 0 || to >= row.Length) return;
        var other = row[to];
        WidgetPlacements = WidgetPlacements.Select(x => x.Id == id ? x with { Order = other.Order } :
            x.Id == other.Id ? x with { Order = item.Order } : x).ToList();
        Normalize();
    }
    public void ChangeWidgetRow(string id, IReadOnlyList<string> enabledIds)
    {
        EnsurePlacements(enabledIds);
        var item = WidgetPlacements.FirstOrDefault(x => x.Id == id);
        if (item is null) return;
        int row = 1 - item.Row, order = WidgetPlacements.Count(x => x.Row == row);
        WidgetPlacements = WidgetPlacements.Select(x => x.Id == id ? x with { Row = row, Order = order } : x).ToList();
        Normalize();
    }
}

public static class WidgetPaging
{
    public static string NormalizeLayout(string? layout) => layout is "twoRows" or "customRows" ? layout : "horizontal";
    public static string NormalizeAlignment(string? alignment) => alignment is "center" or "right" ? alignment : "left";
    public static bool ValidId(string? id) => !string.IsNullOrWhiteSpace(id) && id.Length <= 256 && !id.Any(char.IsControl);
    public static IReadOnlyList<WidgetPlacement> NormalizePlacements(IEnumerable<WidgetPlacement>? placements)
    {
        var seen = new HashSet<string>(StringComparer.Ordinal);
        var valid = (placements ?? []).Where(x => x is not null && ValidId(x.Id) && seen.Add(x.Id)).Take(128)
            .Select(x => x with { Row = Math.Clamp(x.Row, 0, 1) }).OrderBy(x => x.Row).ThenBy(x => x.Order)
            .ThenBy(x => x.Id, StringComparer.Ordinal).ToArray();
        return Array.AsReadOnly(valid.GroupBy(x => x.Row).SelectMany(row => row.Select((x, order) => x with { Order = order })).ToArray());
    }
    public static int PageCount(int itemCount, int itemsPerPage) =>
        itemCount <= 0 ? 0 : (itemCount + Math.Clamp(itemsPerPage, 1, WidgetLimits.MaxItemsPerSlot) - 1) / Math.Clamp(itemsPerPage, 1, WidgetLimits.MaxItemsPerSlot);
    public static IReadOnlyList<T> Page<T>(IReadOnlyList<T> items, int page, int itemsPerPage)
    {
        int count = PageCount(items.Count, itemsPerPage);
        if (count == 0) return [];
        int normalized = ((page % count) + count) % count;
        return items.Skip(normalized * Math.Clamp(itemsPerPage, 1, WidgetLimits.MaxItemsPerSlot)).Take(Math.Clamp(itemsPerPage, 1, WidgetLimits.MaxItemsPerSlot)).ToArray();
    }
    public static (int Row, int Column) Cell(int index, int visibleCount, string layout) => layout == "twoRows" ?
        (index % 2, index / 2) : (0, index);

    public static IReadOnlyList<WidgetCell<T>> LayoutPage<T>(IReadOnlyList<T> items, Func<T, string> id,
        int page, int itemsPerPage, string layout, IEnumerable<WidgetPlacement>? placements = null)
    {
        if (layout != "customRows") return Page(items, page, itemsPerPage)
            .Select((item, i) => { var cell = Cell(i, items.Count, layout); return new WidgetCell<T>(item, cell.Row, cell.Column); }).ToArray();
        var positions = NormalizePlacements(placements).ToDictionary(x => x.Id, StringComparer.Ordinal);
        var ordered = items.Select((item, index) => (item, index, placement: positions.GetValueOrDefault(id(item))))
            .OrderBy(x => x.placement?.Row ?? 0).ThenBy(x => x.placement?.Order ?? int.MaxValue)
            .ThenBy(x => x.placement is null ? x.index : 0).ThenBy(x => id(x.item), StringComparer.Ordinal).ToArray();
        int[] columns = [0, 0];
        return Page(ordered, page, itemsPerPage).Select(x => {
            int row = x.placement?.Row ?? 0;
            return new WidgetCell<T>(x.item, row, columns[row]++);
        }).ToArray();
    }
}
