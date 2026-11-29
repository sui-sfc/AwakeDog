using System.Diagnostics;
using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using AwakeDog.Core.Utilities;

namespace AwakeDog.Platform;

public sealed class WindowsProcessScanner : IProcessScanner
{
    private static readonly HashSet<string> ExcludedPickerProcesses = new(StringComparer.OrdinalIgnoreCase)
    {
        "idle",
        "system",
        "registry",
        "smss",
        "csrss",
        "wininit",
        "services",
        "lsass",
        "svchost",
        "memory compression",
        "awakedog",
    };

    public IReadOnlyCollection<string> GetRunningProcessNames()
    {
        var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var processes = Process.GetProcesses();

        foreach (var process in processes)
        {
            try
            {
                if (!string.IsNullOrWhiteSpace(process.ProcessName))
                {
                    names.Add(process.ProcessName);
                }
            }
            catch
            {
                // Ignore transient or access-denied processes.
            }
            finally
            {
                process.Dispose();
            }
        }

        return names;
    }

    public IReadOnlyList<RunningProcessInfo> GetRunningProcesses()
    {
        var byKey = new Dictionary<string, RunningProcessInfo>(StringComparer.OrdinalIgnoreCase);
        var processes = Process.GetProcesses();

        foreach (var process in processes)
        {
            try
            {
                var rawName = process.ProcessName;
                var key = ProcessNameMatcher.NormalizeKey(rawName);
                if (key.Length == 0 || ExcludedPickerProcesses.Contains(key))
                {
                    continue;
                }

                string? title = null;
                try
                {
                    if (!string.IsNullOrWhiteSpace(process.MainWindowTitle))
                    {
                        title = process.MainWindowTitle.Trim();
                    }
                }
                catch
                {
                    // MainWindowTitle may be inaccessible for elevated/system processes.
                }

                var displayName = ProcessNameMatcher.FormatDisplayName(rawName);

                if (!byKey.TryGetValue(key, out var existing))
                {
                    byKey[key] = new RunningProcessInfo(rawName, displayName, title);
                }
                else if (string.IsNullOrWhiteSpace(existing.WindowTitle) && !string.IsNullOrWhiteSpace(title))
                {
                    byKey[key] = new RunningProcessInfo(rawName, displayName, title);
                }
            }
            catch
            {
                // Ignore processes that exit while enumerating.
            }
            finally
            {
                process.Dispose();
            }
        }

        return byKey.Values
            .OrderByDescending(p => !string.IsNullOrWhiteSpace(p.WindowTitle))
            .ThenBy(p => p.DisplayName, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }
}
