using System;
using System.Collections.Generic;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Sello;

/// <summary>A webhook's body: its metadata and, as <see cref="Data"/>, the resource as the API represents it.</summary>
public sealed partial class WebhookEvent
{
    /// <summary>The event's id, type and time.</summary>
    [JsonPropertyName("metadata")]
    public WebhookEventMetadata Metadata { get; set; } = default!;

    /// <summary>The resource; <c>AsDocument()</c>, <c>AsAnnulment()</c>… read it.</summary>
    [JsonPropertyName("data")]
    public JsonElement Data { get; set; }

    private T? As<T>(string prefix, params string[] others) where T : class
    {
        var t = Metadata.EventType.Value ?? "";
        if (!t.StartsWith(prefix, StringComparison.Ordinal) || others.Any(o => t.StartsWith(o, StringComparison.Ordinal))) return null;
        return Data.Deserialize<T>(SelloJson.Options);
    }
}

/// <summary>The webhooks' signatures.</summary>
public static class Webhooks
{
    /// <summary><c>t=&lt;unix&gt;,v1=&lt;hex&gt;</c>: what <see cref="Verify(string, string?, IEnumerable{string}, TimeSpan?, DateTimeOffset?)"/> checks.</summary>
    public const string SignatureHeader = "Sello-Signature";

    /// <summary>The event's <c>metadata.eid</c>, the same in every retry: deduplicate by it.</summary>
    public const string EventIdHeader = "Sello-Event-Id";

    /// <summary>The event's type.</summary>
    public const string EventTypeHeader = "Sello-Event-Type";

    /// <summary>The delivery's id.</summary>
    public const string DeliveryIdHeader = "Sello-Delivery-Id";

    /// <inheritdoc cref="Verify(byte[], string?, IEnumerable{string}, TimeSpan?, DateTimeOffset?)"/>
    public static WebhookEvent Verify(string payload, string? signature, IEnumerable<string> secrets, TimeSpan? tolerance = null, DateTimeOffset? now = null) =>
        Verify(Encoding.UTF8.GetBytes(payload), signature, secrets, tolerance, now);

    /// <summary>
    /// The event of a webhook request, once its <c>Sello-Signature</c> verifies with one of <paramref name="secrets"/>:
    /// the HMAC-SHA256 of <c>&lt;t&gt;.&lt;raw body&gt;</c>, keyed by the webhook's secret, with <c>t</c> within
    /// <paramref name="tolerance"/> (5 minutes) of now. Pass the body as it came, and every secret that may sign it
    /// (for 24 hours after a rotation, both). Throws <see cref="WebhookVerificationException"/> otherwise.
    /// </summary>
    public static WebhookEvent Verify(byte[] payload, string? signature, IEnumerable<string> secrets, TimeSpan? tolerance = null, DateTimeOffset? now = null)
    {
        var malformed = new WebhookVerificationException("the signature isn't t=<unix>,v1=<hex>", "malformed");
        if (string.IsNullOrEmpty(signature)) throw malformed;
        string? t = null;
        var sigs = new List<string>();
        foreach (var part in signature.Split(','))
        {
            var i = part.IndexOf('=');
            if (i < 0) throw malformed;
            var k = part[..i].Trim();
            var v = part[(i + 1)..].Trim();
            if (k == "t") t = v;
            else if (k == "v1") sigs.Add(v);
        }
        if (t is null || sigs.Count == 0 || !long.TryParse(t, out var unix)) throw malformed;
        var age = (now ?? DateTimeOffset.UtcNow).ToUnixTimeSeconds() - unix;
        if (Math.Abs(age) > (tolerance ?? TimeSpan.FromMinutes(5)).TotalSeconds)
            throw new WebhookVerificationException("the signature's time is outside the tolerance", "expired");
        var signed = Encoding.UTF8.GetBytes(t + ".").Concat(payload).ToArray();
        foreach (var secret in secrets)
        {
            var want = Encoding.ASCII.GetBytes(Convert.ToHexString(HMACSHA256.HashData(Encoding.UTF8.GetBytes(secret), signed)).ToLowerInvariant());
            if (sigs.Any(s => CryptographicOperations.FixedTimeEquals(Encoding.ASCII.GetBytes(s), want)))
                return JsonSerializer.Deserialize<WebhookEvent>(payload, SelloJson.Options)!;
        }
        throw new WebhookVerificationException("no v1 signature matches the secret", "mismatch");
    }

    /// <inheritdoc cref="Verify(byte[], string?, IEnumerable{string}, TimeSpan?, DateTimeOffset?)"/>
    public static WebhookEvent Verify(string payload, string? signature, string secret, TimeSpan? tolerance = null, DateTimeOffset? now = null) =>
        Verify(payload, signature, new[] { secret }, tolerance, now);
}
