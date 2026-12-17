using System.Text.Json;
using Xunit;

namespace Sello.Tests;

public class WebhookTests
{
    public sealed record Vector(string Name, string Body, string Header, string[] Secrets, long Now, long Tolerance, string? Error);

    public static IEnumerable<object[]> Vectors()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "webhooks.json");
        using var doc = JsonDocument.Parse(File.ReadAllText(path));
        foreach (var v in doc.RootElement.GetProperty("vectors").EnumerateArray())
            yield return new object[] { v.GetProperty("name").GetString()! };
    }

    private static Vector Find(string name)
    {
        using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "webhooks.json")));
        foreach (var v in doc.RootElement.GetProperty("vectors").EnumerateArray())
            if (v.GetProperty("name").GetString() == name)
                return new Vector(name, v.GetProperty("body").GetString()!, v.GetProperty("header").GetString()!,
                    v.GetProperty("secrets").EnumerateArray().Select(s => s.GetString()!).ToArray(),
                    v.GetProperty("now").GetInt64(), v.GetProperty("tolerance").GetInt64(),
                    v.TryGetProperty("error", out var e) ? e.GetString() : null);
        throw new KeyNotFoundException(name);
    }

    [Theory]
    [MemberData(nameof(Vectors))]
    public void TheNotifiersSignatures(string name)
    {
        var v = Find(name);
        WebhookEvent Verify() => Webhooks.Verify(v.Body, v.Header, v.Secrets, TimeSpan.FromSeconds(v.Tolerance), DateTimeOffset.FromUnixTimeSeconds(v.Now));
        if (v.Error is null)
        {
            var e = Verify();
            Assert.Equal(WebhookEventType.DocumentAccepted, e.Metadata.EventType);
            Assert.Equal("01M4ZPXYG0ZWK89QT1070320GF", e.AsDocument()!.Id);
            Assert.Null(e.AsDocumentBatch());
            return;
        }
        Assert.Equal(v.Error, Assert.Throws<WebhookVerificationException>(Verify).Reason);
    }
}
