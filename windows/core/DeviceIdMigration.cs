using System.Text.RegularExpressions;

namespace NexoBar.Core;

// R4c. The service writes gpu:<n> (PCI address order) and disk:<n> (physical drive number). The profile written before it holds the
// LibreHardwareMonitor identifier (gpu:/gpu-nvidia/0, gpu:/gpu-intel-integrated/<device path>). The migration renames each GPU indicator
// in every place the profile keeps an id, so no indicator, slot position, label or visibility is lost and AutoAdd never sees a "new" GPU.
// Disks need no rename: disk:<n> is the physical drive number in both producers (DiskReadings and nexobar-sensores' disco.rs).
public static class DeviceIdMigration
{
    private sealed record Hint(GpuVendor Vendor, string? Device, bool? Integrated, int Ordinal);

    // Reads the vendor, the device id, the integrated flag and the ordinal out of an old identifier; null when it says nothing usable.
    private static Hint? Parse(string id)
    {
        string text;
        try { text = Uri.UnescapeDataString(id["gpu:".Length..]); } catch (UriFormatException) { text = id["gpu:".Length..]; }
        string lower = text.ToLowerInvariant();
        var vendor = lower.Contains("nvidia") ? GpuVendor.Nvidia : lower.Contains("amd") || lower.Contains("radeon") ? GpuVendor.Amd : lower.Contains("intel") ? GpuVendor.Intel : GpuVendor.Unknown;
        var pci = Regex.Match(lower, "ven_([0-9a-f]{4})&dev_([0-9a-f]{4})");
        if (pci.Success)
        {
            var byPci = pci.Groups[1].Value switch { "10de" => GpuVendor.Nvidia, "1002" or "1022" => GpuVendor.Amd, "8086" => GpuVendor.Intel, _ => GpuVendor.Unknown };
            if (byPci != GpuVendor.Unknown) vendor = byPci;
        }
        if (vendor == GpuVendor.Unknown) return null;
        bool? integrated = lower.Contains("integrated") ? true : lower.Contains("discrete") ? false : null;
        var ordinal = Regex.Match(lower, "/(\\d+)$");
        return new(vendor, pci.Success ? pci.Groups[2].Value : null, integrated, ordinal.Success && int.TryParse(ordinal.Groups[1].Value, out int n) ? n : 0);
    }

    private static string Parked(string id, Preferences preferences, IReadOnlyCollection<string> taken)
    {
        string stem = preferences.DevicePci.TryGetValue(id, out var pci) ? "gpu:" + Regex.Replace(pci, "[:@.]", "-") : "gpu:old-" + new string(id.Where(char.IsAsciiDigit).ToArray());
        string name = stem;
        for (int n = 2; taken.Contains(name); n++) name = stem + "-" + n;
        return name;
    }

    // Matches the profile's GPU indicators to the GPUs the service reports and renames the ids. Returns whether anything changed.
    // Safe to run on every new reading: with nothing to match it changes nothing.
    public static bool Apply(Preferences preferences, IReadOnlyList<ServiceGpu> gpus)
    {
        if (gpus.Count == 0) return false;
        preferences.DevicePci ??= []; preferences.GpuAliases ??= [];
        var prefIds = preferences.Indicators.Select(p => p.Id).Where(id => id.StartsWith("gpu:", StringComparison.Ordinal)).ToList();
        var map = new Dictionary<string, string>(StringComparer.Ordinal);
        var learned = new Dictionary<string, string>(StringComparer.Ordinal);
        var matchedPref = new HashSet<string>(StringComparer.Ordinal);
        var matchedFile = new HashSet<string>(StringComparer.Ordinal);
        void Match(string pref, ServiceGpu gpu) { matchedPref.Add(pref); matchedFile.Add(gpu.Id); if (pref != gpu.Id) map[pref] = gpu.Id; }

        // A. By the PCI address stored at the last match: the id may have moved, the GPU is the same.
        foreach (var gpu in gpus.Where(g => g.Pci is not null))
            if (prefIds.FirstOrDefault(id => !matchedPref.Contains(id) && preferences.DevicePci.TryGetValue(id, out var stored) && stored == gpu.Pci) is { } id) Match(id, gpu);

        var byAddress = new HashSet<string>(matchedFile, StringComparer.Ordinal);

        // B. Old identifiers (no stored address, not gpu:<n>): by manufacturer and device id, then by class (integrated or not) and order.
        var legacy = prefIds.Where(id => !matchedPref.Contains(id) && !DeviceId.IsCanonical(id, "gpu") && !preferences.DevicePci.ContainsKey(id))
            .Select((id, index) => (id, index, hint: Parse(id))).Where(x => x.hint is not null).ToList();
        foreach (var old in legacy.Where(x => x.hint!.Device is not null).ToArray())
            if (gpus.FirstOrDefault(g => !matchedFile.Contains(g.Id) && g.Vendor == old.hint!.Vendor && g.Pci is not null && DeviceId.PciParts(g.Pci) is { } parts && parts.Device == old.hint.Device) is { } hit)
            { Match(old.id, hit); learned[old.id] = hit.Id; legacy.Remove(old); }
        foreach (var vendor in legacy.Select(x => x.hint!.Vendor).Distinct().ToArray())
        {
            var olds = legacy.Where(x => x.hint!.Vendor == vendor).OrderBy(x => x.hint!.Integrated == true ? 0 : 1).ThenBy(x => x.hint!.Ordinal).ThenBy(x => x.index).ToList();
            var files = gpus.Where(g => !matchedFile.Contains(g.Id) && g.Vendor == vendor).ToList();
            foreach (bool integrated in new[] { true, false })
                foreach (var old in olds.Where(x => (x.hint!.Integrated ?? false) == integrated).ToArray())
                    if (files.FirstOrDefault(g => g.Integrated == integrated) is { } hit) { Match(old.id, hit); learned[old.id] = hit.Id; olds.Remove(old); files.Remove(hit); }
            foreach (var old in olds.ToArray())
                if (files.FirstOrDefault() is { } hit) { Match(old.id, hit); learned[old.id] = hit.Id; olds.Remove(old); files.Remove(hit); }
        }

        // B2. An old identifier that Phase B could not pair describes a GPU that Phase A matched by address (never one that Phase B just paired): the old collector ran while the service
        // was away and Discover added it again. It is the same GPU, so the alias is learned and the duplicate goes (with its slot entries).
        var duplicates = new HashSet<string>(StringComparer.Ordinal);
        var spare = gpus.Where(g => byAddress.Contains(g.Id)).ToList();
        var leftovers = legacy.Where(x => !matchedPref.Contains(x.id)).ToList();
        foreach (var vendor in leftovers.Select(x => x.hint!.Vendor).Distinct().ToArray())
            foreach (var old in leftovers.Where(x => x.hint!.Vendor == vendor).OrderBy(x => x.hint!.Integrated == true ? 0 : 1).ThenBy(x => x.hint!.Ordinal).ThenBy(x => x.index).ToArray())
            {
                bool Fits(ServiceGpu g) => g.Vendor == vendor && (old.hint!.Device is null || g.Pci is not null && DeviceId.PciParts(g.Pci) is { } parts && parts.Device == old.hint.Device);
                var hit = spare.FirstOrDefault(g => Fits(g) && g.Integrated == (old.hint!.Integrated ?? false)) ?? spare.FirstOrDefault(Fits);
                if (hit is null) continue;
                learned[old.id] = hit.Id; duplicates.Add(old.id); spare.Remove(hit);
            }

        // C. A gpu:<n> that was never matched and still names a GPU in the file keeps its place; its address is stored below.
        foreach (var id in prefIds.Where(id => !matchedPref.Contains(id) && DeviceId.IsCanonical(id, "gpu") && !preferences.DevicePci.ContainsKey(id)))
            if (gpus.FirstOrDefault(g => g.Id == id && !matchedFile.Contains(g.Id)) is { } gpu) Match(id, gpu);

        // A target already held by another indicator: a gpu:<n> created before the migration and never matched is dropped (its slots go to the
        // migrated one); any other holder (a GPU that left, or changed order) is parked under its address so it returns by Phase A.
        var dropped = new HashSet<string>(duplicates, StringComparer.Ordinal);
        var taken = new HashSet<string>(prefIds.Concat(map.Values), StringComparer.Ordinal);
        foreach (string target in map.Values.ToArray())
            if (prefIds.Contains(target) && !matchedPref.Contains(target))
            {
                if (DeviceId.IsCanonical(target, "gpu") && !preferences.DevicePci.ContainsKey(target)) dropped.Add(target);
                else { string parked = Parked(target, preferences, taken); taken.Add(parked); map[target] = parked; }
            }

        bool changed = false;
        if (map.Count > 0 || dropped.Count > 0)
        {
            string Map(string id) => map.TryGetValue(id, out var to) ? to : id;
            var seen = new HashSet<string>(StringComparer.Ordinal);
            preferences.Indicators = preferences.Indicators.Where(p => !dropped.Contains(p.Id)).Select(p => p with { Id = Map(p.Id) }).Where(p => seen.Add(p.Id)).ToList();
            var displays = preferences.Displays;
            displays.WidgetPlacements = displays.WidgetPlacements.Where(x => !dropped.Contains(x.Id)).Select(x => x with { Id = Map(x.Id) }).ToList();
            if (displays.WidgetSlots is not null)
                foreach (var slot in displays.WidgetSlots) slot.Items = slot.Items.Where(x => !dropped.Contains(x.Id)).Select(x => x with { Id = Map(x.Id) }).ToList();
            displays.WidgetKnownIds = displays.WidgetKnownIds.Where(id => !dropped.Contains(id)).Select(Map).ToList();
            displays.Normalize();
            preferences.DevicePci = preferences.DevicePci.Where(x => !dropped.Contains(x.Key)).GroupBy(x => Map(x.Key)).ToDictionary(g => g.Key, g => g.Last().Value);
            preferences.GpuAliases = preferences.GpuAliases.ToDictionary(x => x.Key, x => Map(x.Value));
            changed = true;
        }
        foreach (var (old, id) in learned) if (!preferences.GpuAliases.TryGetValue(old, out var current) || current != id) { preferences.GpuAliases[old] = id; changed = true; }
        // Store the address of every GPU the service reports, so the next reorder is matched by address (bounded: the profile stays small).
        foreach (var gpu in gpus.Where(g => g.Pci is not null))
            if (!preferences.DevicePci.TryGetValue(gpu.Id, out var stored) || stored != gpu.Pci) { preferences.DevicePci[gpu.Id] = gpu.Pci!; changed = true; }
        if (preferences.DevicePci.Count > 64) preferences.DevicePci = preferences.DevicePci.Take(64).ToDictionary(x => x.Key, x => x.Value);
        return changed;
    }
}
