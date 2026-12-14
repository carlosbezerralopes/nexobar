namespace NexoBar.Core;

// Limits shared by the app, the bridge and the widget. Width 600 is a NexoBar limit, not an SDK one (test on the host first).
public static class WidgetLimits
{
    public const int SlotCount = 3, MaxRows = 2, MaxItemsPerSlot = 12, ColumnWidth = 150;
    public const int MinWidth = 120, MaxWidth = 600;
    public const int MaxRowGap = 12, MaxNameLength = 32, MaxKnownIds = 512;
}

// A slot is a named layout (up to 12 items, 1 or 2 rows, no paging). An instance on the host chooses which slot it shows.
public sealed class WidgetSlot
{
    public string Id { get; set; } = "1";              // "1" | "2" | "3"
    public string Name { get; set; } = "Principal";    // up to 32 characters, no control characters
    public bool Enabled { get; set; } = true;
    public int Rows { get; set; } = 2;                 // 1..2
    public int? Width { get; set; }                    // null = automatic; 120..MaxWidth
    public string Alignment { get; set; } = "left";    // left | center | right
    public int RowGap { get; set; } = 4;               // 0..12
    public bool ShowNames { get; set; } = true;
    public string AutoAdd { get; set; } = "none";      // none | hardware | ai | all
    public List<WidgetPlacement> Items { get; set; } = [];
    // Memory only: set by "Identificar", sent to the widget as data, never persisted.
    [System.Text.Json.Serialization.JsonIgnore] public DateTimeOffset? HighlightUntil { get; set; }
    public WidgetSlot Clone() { var copy = (WidgetSlot)MemberwiseClone(); copy.Items = Items.ToList(); return copy; }
}

// Pure operations over slots; the settings page only calls these.
public static class WidgetSlotOps
{
    public static readonly string[] Ids = ["1", "2", "3"];
    public static readonly string[] AutoAddModes = ["none", "hardware", "ai", "all"];
    public static readonly string[] PresetNames = ["factory", "two", "three", "one"];
    public static string DefaultName(string id) => id switch { "2" => "Hardware", "3" => "IA", _ => "Principal" };
    public static string DefaultAutoAdd(string id) => id switch { "2" => "hardware", "3" => "ai", _ => "all" };
    public static string NormalizeAutoAdd(string? mode, string id) => mode is "none" or "hardware" or "ai" or "all" ? mode : DefaultAutoAdd(id);
    public static string SafeName(string? name, string id)
    {
        string text = new string((name ?? "").Where(c => !char.IsControl(c)).ToArray()).Trim();
        if (text.Length > WidgetLimits.MaxNameLength) text = text[..WidgetLimits.MaxNameLength].Trim();
        return text.Length == 0 ? DefaultName(id) : text;
    }
    public static WidgetSlot DefaultSlot(string id) => new()
    {
        Id = id, Name = DefaultName(id), Rows = id == "2" ? 1 : 2, AutoAdd = DefaultAutoAdd(id)
    };
    public static List<WidgetSlot> Clone(IEnumerable<WidgetSlot>? slots) => (slots ?? []).Select(s => s.Clone()).ToList();
    public static WidgetSlot? Find(IEnumerable<WidgetSlot>? slots, string? id) => slots?.FirstOrDefault(s => s.Id == id);

    // Exactly three slots ("1", "2", "3"), valid ids, no repeated id inside a slot, rows 1..2, at most 12 items, compact order per row.
    // Existing objects are fixed in place so the page keeps its references.
    public static List<WidgetSlot> Normalize(IEnumerable<WidgetSlot>? slots)
    {
        var given = (slots ?? []).Where(s => s is not null).ToArray();
        var result = new List<WidgetSlot>(WidgetLimits.SlotCount);
        foreach (string id in Ids)
        {
            var slot = given.FirstOrDefault(s => s.Id == id) ?? DefaultSlot(id);
            slot.Id = id;
            Fix(slot);
            result.Add(slot);
        }
        return result;
    }
    // Everything but the id: name, rows, width, alignment, gap, mode and a valid, compact, bounded item list.
    static void Fix(WidgetSlot slot)
    {
        slot.Name = SafeName(slot.Name, slot.Id);
        slot.Rows = Math.Clamp(slot.Rows, 1, WidgetLimits.MaxRows);
        slot.Width = slot.Width is { } w ? Math.Clamp(w, WidgetLimits.MinWidth, WidgetLimits.MaxWidth) : null;
        slot.Alignment = WidgetPaging.NormalizeAlignment(slot.Alignment);
        slot.RowGap = Math.Clamp(slot.RowGap, 0, WidgetLimits.MaxRowGap);
        slot.AutoAdd = NormalizeAutoAdd(slot.AutoAdd, slot.Id);
        var seen = new HashSet<string>(StringComparer.Ordinal);
        int lastRow = slot.Rows - 1;
        var items = (slot.Items ?? []).Where(x => x is not null && WidgetPaging.ValidId(x.Id) && seen.Add(x.Id))
            .Select(x => x with { Row = Math.Clamp(x.Row, 0, lastRow) })
            .OrderBy(x => x.Row).ThenBy(x => x.Order).ThenBy(x => x.Id, StringComparer.Ordinal)
            .Take(WidgetLimits.MaxItemsPerSlot).ToArray();
        slot.Items = items.GroupBy(x => x.Row).SelectMany(row => row.Select((x, order) => x with { Order = order })).ToList();
    }
    public static List<string> NormalizeKnownIds(IEnumerable<string>? ids) => (ids ?? []).Where(WidgetPaging.ValidId)
        .Distinct(StringComparer.Ordinal).TakeLast(WidgetLimits.MaxKnownIds).ToList();

    public static IReadOnlyList<string> RowIds(WidgetSlot slot, int row) =>
        slot.Items.Where(x => x.Row == row).OrderBy(x => x.Order).Select(x => x.Id).ToArray();
    public static bool Contains(WidgetSlot slot, string id) => slot.Items.Any(x => x.Id == id);
    // Number of slots that show the indicator (the palette chip counter).
    public static int SlotsWith(IEnumerable<WidgetSlot> slots, string id) => slots.Count(s => Contains(s, id));

    // Width the widget gets: the chosen one or as many 150 px columns as the widest row of enabled items (same rule as the old groups).
    public static int EffectiveWidth(WidgetSlot slot, IReadOnlyCollection<string> enabledIds)
    {
        if (slot.Width is { } fixedWidth) return Math.Clamp(fixedWidth, WidgetLimits.MinWidth, WidgetLimits.MaxWidth);
        var enabled = enabledIds is ISet<string> set ? set : enabledIds.ToHashSet(StringComparer.Ordinal);
        int columns = slot.Items.Where(x => enabled.Contains(x.Id)).GroupBy(x => x.Row).Select(g => g.Count()).DefaultIfEmpty(1).Max();
        return Math.Clamp(columns * WidgetLimits.ColumnWidth, WidgetLimits.ColumnWidth, WidgetLimits.MaxWidth);
    }

    // Adds at (row, index); false when the id is invalid, repeated in the slot or the slot is full.
    public static bool Add(WidgetSlot slot, string id, int row, int index)
    {
        if (!WidgetPaging.ValidId(id) || Contains(slot, id) || slot.Items.Count >= WidgetLimits.MaxItemsPerSlot) return false;
        row = Math.Clamp(row, 0, Math.Clamp(slot.Rows, 1, WidgetLimits.MaxRows) - 1);
        index = Math.Clamp(index, 0, slot.Items.Count(x => x.Row == row));
        slot.Items = slot.Items.Select(x => x.Row == row && x.Order >= index ? x with { Order = x.Order + 1 } : x)
            .Append(new WidgetPlacement(id, row, index)).ToList();
        Fix(slot);
        return true;
    }
    public static bool Remove(WidgetSlot slot, string id)
    {
        if (slot.Items.RemoveAll(x => x.Id == id) == 0) return false;
        Fix(slot);
        return true;
    }
    // Inside one slot; index counts the row after the item left it.
    public static bool Move(WidgetSlot slot, string id, int row, int index)
    {
        if (!Contains(slot, id)) return false;
        var backup = slot.Items.ToList();
        Remove(slot, id);
        if (Add(slot, id, row, index)) return true;
        slot.Items = backup; return false;
    }
    // Across slots (or inside one). A target that already has the indicator only loses it from the source; a full target refuses and changes nothing.
    public static bool Move(IReadOnlyList<WidgetSlot> slots, string id, string fromSlotId, string toSlotId, int row, int index)
    {
        var from = Find(slots, fromSlotId); var to = Find(slots, toSlotId);
        if (from is null || to is null || !Contains(from, id)) return false;
        if (ReferenceEquals(from, to)) return Move(from, id, row, index);
        if (Contains(to, id)) return Remove(from, id);
        if (to.Items.Count >= WidgetLimits.MaxItemsPerSlot) return false;
        Remove(from, id);
        return Add(to, id, row, index);
    }
    // 2 -> 1 appends the second row to the end of the first; 1 -> 2 leaves the new row empty.
    public static void SetRows(WidgetSlot slot, int rows)
    {
        rows = Math.Clamp(rows, 1, WidgetLimits.MaxRows);
        if (rows == 1 && slot.Rows > 1)
        {
            int first = slot.Items.Count(x => x.Row == 0);
            slot.Items = slot.Items.Select(x => x.Row == 0 ? x : x with { Row = 0, Order = first + x.Order }).ToList();
        }
        slot.Rows = rows;
        Fix(slot);
    }

    // ---- factory, presets, migration -------------------------------------------------------------------------------
    static int HardwareRank(string id) => id == "cpu" ? 0 : id.StartsWith("gpu:", StringComparison.Ordinal) ? 1 : id == "memory" ? 2 :
        id.StartsWith("disk:", StringComparison.Ordinal) ? 3 : 4;
    static int ProviderRank(string id) => ClaudeSources.IsClaudeId(id) ? 0 : id switch { "antigravity" => 1, "kiro" => 2, "codex" => 3, _ => 4 };
    // Stable by rank, then by the order given (preference order).
    static List<string> Ordered(IEnumerable<string> ids, Func<string, int> rank) =>
        ids.Select((id, index) => (id, index)).OrderBy(x => rank(x.id)).ThenBy(x => x.index).Select(x => x.id).ToList();
    static List<WidgetPlacement> Row(IEnumerable<string> ids, int row) => ids.Select((id, order) => new WidgetPlacement(id, row, order)).ToList();
    static WidgetSlot Make(string id, string name, int rows, IEnumerable<WidgetPlacement> items, bool enabled = true, string? autoAdd = null) =>
        new() { Id = id, Name = name, Rows = rows, Enabled = enabled, AutoAdd = autoAdd ?? DefaultAutoAdd(id), Items = items.ToList() };

    // Fresh profile: Principal (everything, 2 rows) · Hardware (1 row) · IA (Claude row, other agents row). Only enabled indicators.
    public static List<WidgetSlot> Factory(IReadOnlyList<string> enabledIds) => Preset("factory", enabledIds);

    public static List<WidgetSlot> Preset(string name, IReadOnlyList<string> enabledIds)
    {
        var ids = enabledIds.Where(WidgetPaging.ValidId).Distinct(StringComparer.Ordinal).ToArray();
        var hardware = Ordered(ids.Where(i => !Preferences.IsProvider(i)), HardwareRank);
        var providers = Ordered(ids.Where(Preferences.IsProvider), ProviderRank);
        var claude = providers.Where(ClaudeSources.IsClaudeId).ToList();
        var others = providers.Where(i => !ClaudeSources.IsClaudeId(i)).ToList();
        var principal = Make("1", "Principal", 2, Row(hardware, 0).Concat(Row(providers, 1)));
        var hardwareSlot = Make("2", "Hardware", 1, Row(hardware, 0));
        var aiSlot = Make("3", "IA", 2, Row(claude, 0).Concat(Row(others, 1)));
        var slots = name switch
        {
            // Two widgets: Hardware in one row, IA in two; Slot 1 stays off.
            "two" => [Off(principal), hardwareSlot, aiSlot],
            "three" => [Make("1", "Hardware", 1, Row(hardware, 0)), Make("2", "Claude", 1, Row(claude, 0)), Make("3", "Outras IAs", 1, Row(others, 0))],
            "one" => [principal, Off(hardwareSlot), Off(aiSlot)],
            _ => new List<WidgetSlot> { principal, hardwareSlot, aiSlot }
        };
        if (name == "three") { slots[0].AutoAdd = "hardware"; slots[1].AutoAdd = "ai"; slots[2].AutoAdd = "none"; }
        return Normalize(slots);
    }
    static WidgetSlot Off(WidgetSlot slot) { slot.Enabled = false; return slot; }

    // Replaces the three slots and returns the previous ones (the page keeps them for "Desfazer").
    public static List<WidgetSlot> ApplyPreset(DisplayOptions displays, string name, IReadOnlyList<string> enabledIds)
    {
        var previous = Clone(displays.WidgetSlots);
        displays.WidgetSlots = Preset(name, enabledIds);
        return previous;
    }

    // A profile without slots (WidgetSlots == null) becomes three slots from the old global layout. Runs once; old fields stay in the JSON
    // (except WidgetRotate, now false) so an older version still finds its layout. Returns false when nothing needed migrating.
    public static bool Migrate(DisplayOptions displays, IReadOnlyList<string> enabledIds, IReadOnlyList<string> allIds)
    {
        if (displays.WidgetSlots is not null) return false;
        var ids = enabledIds.Where(WidgetPaging.ValidId).Distinct(StringComparer.Ordinal).ToArray();
        var source = Source(displays, ids);
        List<WidgetPlacement> Pick(Func<string, bool> filter)
        {
            var kept = source.Where(x => filter(x.Id)).ToArray();
            var rows = kept.Select(x => x.Row).Distinct().Order().ToArray();
            return kept.Select(x => x with { Row = Array.IndexOf(rows, x.Row) }).ToList();
        }
        int RowsOf(List<WidgetPlacement> items) => Math.Max(1, items.Select(x => x.Row).Distinct().Count());
        var all = Pick(_ => true); var hardware = Pick(i => !Preferences.IsProvider(i)); var providers = Pick(Preferences.IsProvider);
        var slots = new List<WidgetSlot>
        {
            Make("1", "Principal", RowsOf(all), all),
            Make("2", "Hardware", RowsOf(hardware), hardware),
            Make("3", "IA", RowsOf(providers), providers)
        };
        slots[0].Width = displays.WidgetWidth;
        foreach (var slot in slots) { slot.Alignment = displays.WidgetAlignment; slot.RowGap = displays.WidgetRowGap; }
        displays.WidgetMigrationDropped = Math.Max(0, slots[0].Items.Count - WidgetLimits.MaxItemsPerSlot);
        displays.WidgetSlots = Normalize(slots);
        displays.WidgetKnownIds = NormalizeKnownIds(allIds.Concat(ids));
        displays.WidgetRotate = false;
        displays.WidgetMigratedAt = DateTimeOffset.Now;
        return true;
    }
    // Old page order without paging: custom rows by (row, order), unplaced ones at the end of row 0; horizontal = one row; twoRows alternates.
    static List<WidgetPlacement> Source(DisplayOptions displays, IReadOnlyList<string> ids)
    {
        string layout = WidgetPaging.NormalizeLayout(displays.WidgetLayout);
        if (layout == "customRows")
        {
            var positions = WidgetPaging.NormalizePlacements(displays.WidgetPlacements).ToDictionary(x => x.Id, StringComparer.Ordinal);
            var ordered = ids.Select((id, index) => (id, index, placement: positions.GetValueOrDefault(id)))
                .OrderBy(x => x.placement?.Row ?? 0).ThenBy(x => x.placement?.Order ?? int.MaxValue)
                .ThenBy(x => x.placement is null ? x.index : 0).ThenBy(x => x.id, StringComparer.Ordinal).ToArray();
            int[] columns = [0, 0];
            return ordered.Select(x => { int row = x.placement?.Row ?? 0; return new WidgetPlacement(x.id, row, columns[row]++); }).ToList();
        }
        return ids.Select((id, index) => { var (row, column) = WidgetPaging.Cell(index, ids.Count, layout); return new WidgetPlacement(id, row, column); }).ToList();
    }

    // ---- new indicators ----------------------------------------------------------------------------------------------
    // An id missing from WidgetKnownIds is new (GPU, disk, Claude account). Enabled ones join each enabled slot whose AutoAdd accepts the
    // category and that has room; then every new id becomes known, so an item the person removed never comes back.
    // Position: GPU before RAM, an extra Claude account after the last Claude, any other agent after the last agent, the rest at the end of row 1.
    public static bool AutoAddNew(DisplayOptions displays, IReadOnlyList<string> enabledIds, IReadOnlyList<string> allIds)
    {
        if (displays.WidgetSlots is null) return false;
        displays.WidgetKnownIds ??= [];
        var known = displays.WidgetKnownIds.ToHashSet(StringComparer.Ordinal);
        var enabled = enabledIds.ToHashSet(StringComparer.Ordinal);
        var fresh = allIds.Where(id => WidgetPaging.ValidId(id) && !known.Contains(id)).Distinct(StringComparer.Ordinal).ToArray();
        if (fresh.Length == 0) return false;
        foreach (string id in fresh.Where(enabled.Contains))
        {
            bool provider = Preferences.IsProvider(id);
            foreach (var slot in displays.WidgetSlots.Where(s => s.Enabled && Accepts(s.AutoAdd, provider)))
            {
                var (row, index) = Position(slot, id, provider);
                Add(slot, id, row, index);
            }
        }
        displays.WidgetKnownIds = NormalizeKnownIds(displays.WidgetKnownIds.Concat(fresh));
        return true;
    }
    static bool Accepts(string mode, bool provider) => mode == "all" || (mode == "ai" && provider) || (mode == "hardware" && !provider);
    static (int Row, int Index) Position(WidgetSlot slot, string id, bool provider)
    {
        var items = slot.Items.OrderBy(x => x.Row).ThenBy(x => x.Order).ToArray();
        if (id.StartsWith("gpu:", StringComparison.Ordinal) && items.FirstOrDefault(x => x.Id == "memory") is { } memory) return (memory.Row, memory.Order);
        IEnumerable<WidgetPlacement> same = ClaudeSources.IsClaudeId(id) ? items.Where(x => ClaudeSources.IsClaudeId(x.Id)) :
            provider ? items.Where(x => Preferences.IsProvider(x.Id)) : items.Where(x => !Preferences.IsProvider(x.Id));
        if (!same.Any() && provider) same = items.Where(x => Preferences.IsProvider(x.Id));
        var last = same.LastOrDefault();
        if (last is not null) return (last.Row, last.Order + 1);
        return (0, items.Count(x => x.Row == 0));
    }
    // Drops Claude accounts that no longer exist; their ids also leave the known list so a re-added account is new again.
    public static bool Forget(DisplayOptions displays, IReadOnlyCollection<string> existingIds)
    {
        if (displays.WidgetSlots is null) return false;
        var present = existingIds.ToHashSet(StringComparer.Ordinal);
        bool changed = false;
        foreach (var slot in displays.WidgetSlots)
            if (slot.Items.RemoveAll(x => x.Id.StartsWith("claude:", StringComparison.Ordinal) && !present.Contains(x.Id)) > 0)
            { Fix(slot); changed = true; }
        changed |= (displays.WidgetKnownIds ??= []).RemoveAll(x => x.StartsWith("claude:", StringComparison.Ordinal) && !present.Contains(x)) > 0;
        return changed;
    }
}
