using System.Text.Json;
using AwakeDog.Core.Models;

namespace AwakeDog.Core.Services;

public sealed class SettingsStore
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true,
        PropertyNameCaseInsensitive = true,
    };

    private readonly object _sync = new();

    public string SettingsFilePath { get; }

    public bool Exists => File.Exists(SettingsFilePath);

    public SettingsStore(string? customFilePath = null)
    {
        if (!string.IsNullOrWhiteSpace(customFilePath))
        {
            SettingsFilePath = customFilePath;
        }
        else
        {
            var appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            SettingsFilePath = Path.Combine(appData, "AwakeDog", "settings.json");
        }
    }

    public AppSettings Load()
    {
        lock (_sync)
        {
            if (!File.Exists(SettingsFilePath))
            {
                return new AppSettings().CloneNormalized();
            }

            try
            {
                var json = File.ReadAllText(SettingsFilePath);
                var parsed = JsonSerializer.Deserialize<AppSettings>(json, JsonOptions);
                return (parsed ?? new AppSettings()).CloneNormalized();
            }
            catch
            {
                // Preserve resilience if settings.json is corrupted; fall back to safe defaults.
                return new AppSettings().CloneNormalized();
            }
        }
    }

    public void Save(AppSettings settings)
    {
        ArgumentNullException.ThrowIfNull(settings);

        var normalized = settings.CloneNormalized();

        lock (_sync)
        {
            var directory = Path.GetDirectoryName(SettingsFilePath);
            if (!string.IsNullOrWhiteSpace(directory))
            {
                Directory.CreateDirectory(directory);
            }

            var json = JsonSerializer.Serialize(normalized, JsonOptions);
            var tempFile = $"{SettingsFilePath}.{Guid.NewGuid():N}.tmp";

            try
            {
                File.WriteAllText(tempFile, json);
                File.Move(tempFile, SettingsFilePath, overwrite: true);
            }
            finally
            {
                if (File.Exists(tempFile))
                {
                    try
                    {
                        File.Delete(tempFile);
                    }
                    catch
                    {
                        // Ignore best-effort cleanup failure.
                    }
                }
            }
        }
    }
}
