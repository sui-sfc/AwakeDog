using System.Net;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using AwakeDog.Core.Models;

namespace AwakeDog.Core.Services;

public sealed class DiscordWebhookNotifier : IWebhookNotifier, IDisposable
{
    private static readonly JsonSerializerOptions PayloadJsonOptions = new()
    {
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    private static readonly HashSet<string> AllowedHosts = new(StringComparer.OrdinalIgnoreCase)
    {
        "discord.com",
        "www.discord.com",
        "canary.discord.com",
        "ptb.discord.com",
        "discordapp.com",
        "www.discordapp.com",
    };

    private readonly HttpClient _httpClient;
    private readonly bool _ownsHttpClient;

    public DiscordWebhookNotifier(HttpClient? httpClient = null)
    {
        if (httpClient is null)
        {
            _httpClient = new HttpClient
            {
                Timeout = TimeSpan.FromSeconds(15),
            };
            _ownsHttpClient = true;
        }
        else
        {
            _httpClient = httpClient;
            _ownsHttpClient = false;
        }
    }

    public bool IsValidWebhookUrl(string? url)
    {
        if (string.IsNullOrWhiteSpace(url))
        {
            return false;
        }

        if (!Uri.TryCreate(url.Trim(), UriKind.Absolute, out var uri))
        {
            return false;
        }

        if (!string.Equals(uri.Scheme, Uri.UriSchemeHttps, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        if (!AllowedHosts.Contains(uri.Host))
        {
            return false;
        }

        return uri.AbsolutePath.StartsWith("/api/webhooks/", StringComparison.OrdinalIgnoreCase)
            && uri.AbsolutePath.Length > "/api/webhooks/".Length;
    }

    public async Task<NotificationResult> SendAsync(
        string webhookUrl,
        NotificationPayload payload,
        CancellationToken cancellationToken = default)
    {
        if (!IsValidWebhookUrl(webhookUrl))
        {
            return new NotificationResult(false, "Discord Webhook URL の形式が正しくありません。");
        }

        try
        {
            var json = BuildRequestBody(payload);
            using var content = new StringContent(json, Encoding.UTF8, "application/json");
            using var response = await _httpClient.PostAsync(webhookUrl.Trim(), content, cancellationToken)
                .ConfigureAwait(false);

            if (response.IsSuccessStatusCode)
            {
                return new NotificationResult(true, null, (int)response.StatusCode);
            }

            if (response.StatusCode == HttpStatusCode.TooManyRequests)
            {
                return new NotificationResult(
                    false,
                    "Discord のレート制限 (HTTP 429) に達しました。送信間隔を広げてください。",
                    (int)response.StatusCode);
            }

            var responseText = await response.Content.ReadAsStringAsync(cancellationToken).ConfigureAwait(false);
            var snippet = responseText.Length > 160 ? responseText[..160] : responseText;
            var message = string.IsNullOrWhiteSpace(snippet)
                ? $"Discord Webhook 送信に失敗しました (HTTP {(int)response.StatusCode})。"
                : $"Discord Webhook 送信に失敗しました (HTTP {(int)response.StatusCode}): {snippet}";

            return new NotificationResult(false, message, (int)response.StatusCode);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            return new NotificationResult(false, "Discord Webhook への送信がタイムアウトしました。");
        }
        catch (HttpRequestException ex)
        {
            return new NotificationResult(false, $"ネットワークエラーにより送信できませんでした: {ex.Message}");
        }
        catch (Exception ex)
        {
            return new NotificationResult(false, $"送信中に予期しないエラーが発生しました: {ex.Message}");
        }
    }

    public static string BuildRequestBody(NotificationPayload payload)
    {
        var (title, description, color) = payload.Kind switch
        {
            NotificationKind.PreventionStarted => (
                "🐕 AwakeDog — スリープ防止を開始しました",
                "監視対象アプリの起動を検知したため、PC のスリープを防止しています。",
                0x3498DB),
            NotificationKind.PreventionStopped => (
                "💤 AwakeDog — スリープ防止を終了しました",
                string.IsNullOrWhiteSpace(payload.Reason)
                    ? "スリープ防止を解除し、通常のスリープ設定に戻しました。"
                    : payload.Reason,
                0x95A5A6),
            NotificationKind.Test => (
                "✅ AwakeDog — テスト通知",
                "Discord Webhook との接続テストに成功しました。",
                0xF1C40F),
            _ => (
                "🐕 AwakeDog — 起動中レポート（スリープ防止中）",
                "監視対象アプリが動作中のため、PC のスリープ防止を継続しています。",
                0x2ECC71),
        };

        var appsText = payload.ActiveProcesses.Count > 0
            ? string.Join(", ", payload.ActiveProcesses.Select(a => $"`{a}`"))
            : "なし";

        var modeText = payload.PreventDisplaySleep
            ? "システム＋画面消灯を防止"
            : "システムのスリープを防止（画面は消灯可）";

        var fields = new List<object>
        {
            new { name = "PC", value = payload.DeviceName, inline = true },
            new { name = "検出中のアプリ", value = appsText, inline = true },
        };

        if (payload.Kind is NotificationKind.Heartbeat or NotificationKind.PreventionStopped)
        {
            fields.Add(new
            {
                name = "連続防止時間",
                value = FormatDuration(payload.ActiveDuration),
                inline = true,
            });
        }

        if (payload.Kind is NotificationKind.Heartbeat or NotificationKind.PreventionStarted)
        {
            fields.Add(new
            {
                name = "動作モード",
                value = modeText,
                inline = false,
            });
        }

        var footerText = payload.Kind is NotificationKind.Heartbeat or NotificationKind.PreventionStarted
            ? $"AwakeDog • 次回定期通知: 約 {payload.HeartbeatIntervalMinutes} 分後"
            : "AwakeDog";

        var body = new
        {
            username = "AwakeDog",
            embeds = new[]
            {
                new
                {
                    title,
                    description,
                    color,
                    fields,
                    timestamp = payload.TimestampUtc.ToString("O"),
                    footer = new { text = footerText },
                },
            },
        };

        return JsonSerializer.Serialize(body, PayloadJsonOptions);
    }

    public static string FormatDuration(TimeSpan duration)
    {
        if (duration < TimeSpan.Zero)
        {
            duration = TimeSpan.Zero;
        }

        if (duration.TotalHours >= 1)
        {
            var totalHours = (int)duration.TotalHours;
            return $"{totalHours}時間{duration.Minutes}分";
        }

        if (duration.TotalMinutes >= 1)
        {
            return $"{duration.Minutes}分{duration.Seconds}秒";
        }

        return $"{duration.Seconds}秒";
    }

    public void Dispose()
    {
        if (_ownsHttpClient)
        {
            _httpClient.Dispose();
        }
    }
}
