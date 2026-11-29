using AwakeDog.Core.Models;

namespace AwakeDog.Core.Services;

public interface IWebhookNotifier
{
    bool IsValidWebhookUrl(string? url);

    Task<NotificationResult> SendAsync(
        string webhookUrl,
        NotificationPayload payload,
        CancellationToken cancellationToken = default);
}
