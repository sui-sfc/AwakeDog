namespace AwakeDog.Core.Utilities;

public static class ProcessNameMatcher
{
    /// <summary>
    /// Normalizes a process name or executable path into a lowercase comparison key
    /// without directory segments or a trailing ".exe" extension.
    /// </summary>
    public static string NormalizeKey(string? rawName)
    {
        if (string.IsNullOrWhiteSpace(rawName))
        {
            return string.Empty;
        }

        var trimmed = rawName.Trim().Trim('"', '\'');
        if (trimmed.Length == 0)
        {
            return string.Empty;
        }

        // Handle both Windows ('\') and POSIX ('/') path separators regardless of host OS.
        var lastSlash = trimmed.LastIndexOfAny(['\\', '/']);
        if (lastSlash >= 0 && lastSlash < trimmed.Length - 1)
        {
            trimmed = trimmed[(lastSlash + 1)..];
        }

        if (trimmed.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = trimmed[..^4];
        }

        return trimmed.Trim().ToLowerInvariant();
    }

    /// <summary>
    /// Formats a user-entered process name into a consistent display form ending with ".exe".
    /// </summary>
    public static string FormatDisplayName(string? rawName)
    {
        var key = NormalizeKey(rawName);
        if (key.Length == 0)
        {
            return string.Empty;
        }

        // Preserve original casing of the executable basename when possible.
        var trimmed = rawName!.Trim().Trim('"', '\'');
        var lastSlash = trimmed.LastIndexOfAny(['\\', '/']);
        if (lastSlash >= 0 && lastSlash < trimmed.Length - 1)
        {
            trimmed = trimmed[(lastSlash + 1)..];
        }

        if (trimmed.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = trimmed[..^4];
        }

        return $"{trimmed.Trim()}.exe";
    }

    /// <summary>
    /// Returns the deduplicated list of configured target apps that are currently running.
    /// </summary>
    public static IReadOnlyList<string> FindMatches(
        IEnumerable<string> configuredTargets,
        IEnumerable<string> runningProcessNames)
    {
        var runningSet = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var proc in runningProcessNames)
        {
            var key = NormalizeKey(proc);
            if (key.Length > 0)
            {
                runningSet.Add(key);
            }
        }

        if (runningSet.Count == 0)
        {
            return Array.Empty<string>();
        }

        var seenKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var matched = new List<string>();

        foreach (var target in configuredTargets)
        {
            var key = NormalizeKey(target);
            if (key.Length == 0 || !runningSet.Contains(key))
            {
                continue;
            }

            if (seenKeys.Add(key))
            {
                matched.Add(FormatDisplayName(target));
            }
        }

        matched.Sort(StringComparer.OrdinalIgnoreCase);
        return matched;
    }
}
