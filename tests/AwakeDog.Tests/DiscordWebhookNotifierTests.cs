using System.Net;
using System.Text;
using System.Text.Json;
using AwakeDog.Core.Models;
using AwakeDog.Core.Services;
using Xunit;

namespace AwakeDog.Tests;

public sealed class DiscordWebhookNotifierTests
{
    private const string ValidWebhookUrl = "https://discord.com/api/webhooks/1234567890/secret-token";

    [Theory]
    [InlineData("https://discord.com/api/webhooks/123/abc", true)]
    [InlineData("https://canary.discord.com/api/webhooks/123/abc", true)]
    [InlineData("https://ptb.discord.com/api/webhooks/123/abc", true)]
    [InlineData("https://discordapp.com/api/webhooks/123/abc", true)]
    [InlineData("http://discord.com/api/webhooks/123/abc", false)]
    [InlineData("https://example.com/api/webhooks/123/abc", false)]
    [InlineData("https://discord.com/channels/123/456", false)]
    [InlineData("", false)]
    [InlineData(null, false)]
    public void IsValidWebhookUrl_ValidatesDiscordEndpoints(string? url, bool expected)
    {
        using var notifier = new DiscordWebhookNotifier();
        Assert.Equal(expected, notifier.IsValidWebhookUrl(url));
    }

    [Fact]
    public async Task SendAsync_PostsExpectedEmbedPayloadAndSucceedsOnNoContent()
    {
        string? capturedBody = null;
        Uri? capturedUri = null;

        var handler = new StubHttpMessageHandler(async request =>
        {
            capturedUri = request.RequestUri;
            capturedBody = await request.Content!.ReadAsStringAsync();
            return new HttpResponseMessage(HttpStatusCode.NoContent);
        });

        using var httpClient = new HttpClient(handler);
        using var notifier = new DiscordWebhookNotifier(httpClient);

        var payload = new NotificationPayload(
            Kind: NotificationKind.Heartbeat,
            DeviceName: "MyGamingPC",
            ActiveProcesses: ["blender.exe", "obs64.exe"],
            ActiveDuration: TimeSpan.FromMinutes(95),
            PreventDisplaySleep: false,
            HeartbeatIntervalMinutes: 30,
            TimestampUtc: new DateTimeOffset(2026, 11, 29, 10, 0, 0, TimeSpan.Zero));

        var result = await notifier.SendAsync(ValidWebhookUrl, payload);

        Assert.True(result.Success);
        Assert.Equal(204, result.StatusCode);
        Assert.Equal(new Uri(ValidWebhookUrl), capturedUri);
        Assert.NotNull(capturedBody);

        using var doc = JsonDocument.Parse(capturedBody!);
        Assert.Equal("AwakeDog", doc.RootElement.GetProperty("username").GetString());
        var embed = doc.RootElement.GetProperty("embeds")[0];
        Assert.Contains("起動中レポート", embed.GetProperty("title").GetString());
        Assert.Contains("30 分後", embed.GetProperty("footer").GetProperty("text").GetString());
        var fields = embed.GetProperty("fields").EnumerateArray().ToList();
        Assert.Contains(fields, f => f.GetProperty("name").GetString() == "PC" && f.GetProperty("value").GetString() == "MyGamingPC");
        Assert.Contains(fields, f => f.GetProperty("name").GetString() == "検出中のアプリ" && f.GetProperty("value").GetString()!.Contains("blender.exe"));
        Assert.Contains(fields, f => f.GetProperty("name").GetString() == "連続防止時間" && f.GetProperty("value").GetString() == "1時間35分");
    }

    [Fact]
    public async Task SendAsync_ReturnsFriendlyMessageOnRateLimit()
    {
        var handler = new StubHttpMessageHandler(_ =>
            Task.FromResult(new HttpResponseMessage(HttpStatusCode.TooManyRequests)));

        using var httpClient = new HttpClient(handler);
        using var notifier = new DiscordWebhookNotifier(httpClient);

        var payload = new NotificationPayload(
            Kind: NotificationKind.Test,
            DeviceName: "PC",
            ActiveProcesses: Array.Empty<string>(),
            ActiveDuration: TimeSpan.Zero,
            PreventDisplaySleep: false,
            HeartbeatIntervalMinutes: 30,
            TimestampUtc: DateTimeOffset.UtcNow);

        var result = await notifier.SendAsync(ValidWebhookUrl, payload);

        Assert.False(result.Success);
        Assert.Equal(429, result.StatusCode);
        Assert.Contains("429", result.ErrorMessage);
    }

    [Fact]
    public async Task SendAsync_RejectsInvalidUrlWithoutMakingHttpRequest()
    {
        var called = false;
        var handler = new StubHttpMessageHandler(_ =>
        {
            called = true;
            return Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK));
        });

        using var httpClient = new HttpClient(handler);
        using var notifier = new DiscordWebhookNotifier(httpClient);

        var payload = new NotificationPayload(
            Kind: NotificationKind.Test,
            DeviceName: "PC",
            ActiveProcesses: Array.Empty<string>(),
            ActiveDuration: TimeSpan.Zero,
            PreventDisplaySleep: false,
            HeartbeatIntervalMinutes: 30,
            TimestampUtc: DateTimeOffset.UtcNow);

        var result = await notifier.SendAsync("https://example.com/not-discord", payload);

        Assert.False(result.Success);
        Assert.False(called);
    }

    [Theory]
    [InlineData(0, "0秒")]
    [InlineData(45, "45秒")]
    [InlineData(125, "2分5秒")]
    [InlineData(3660, "1時間1分")]
    public void FormatDuration_FormatsReadableJapaneseText(int seconds, string expected)
    {
        Assert.Equal(expected, DiscordWebhookNotifier.FormatDuration(TimeSpan.FromSeconds(seconds)));
    }

    private sealed class StubHttpMessageHandler : HttpMessageHandler
    {
        private readonly Func<HttpRequestMessage, Task<HttpResponseMessage>> _responder;

        public StubHttpMessageHandler(Func<HttpRequestMessage, Task<HttpResponseMessage>> responder)
        {
            _responder = responder;
        }

        protected override Task<HttpResponseMessage> SendAsync(
            HttpRequestMessage request,
            CancellationToken cancellationToken)
        {
            return _responder(request);
        }
    }
}
