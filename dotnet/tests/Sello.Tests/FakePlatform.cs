using System.Net;
using System.Text;
using System.Text.Json;

namespace Sello.Tests;

/// <summary>A stand-in for the platform: answers each route with its answers, in order; the last one repeats.</summary>
public sealed class FakePlatform : HttpMessageHandler
{
    public const string Key = "sello_test_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG";
    private readonly Dictionary<string, Queue<Answer>> _routes = new();
    public List<(HttpRequestMessage Request, string Body)> Received { get; } = new();

    public sealed record Answer(int Status = 200, object? Json = null, string? Body = null, Dictionary<string, string>? Headers = null);

    public void On(string method, string path, params Answer[] answers) => _routes[$"{method} {path}"] = new Queue<Answer>(answers);

    public SelloClient Client() => new(new SelloClientOptions { ApiKey = Key, BaseUrl = "https://sello.test", HttpClient = new HttpClient(this) });

    public JsonElement Body(int i) => JsonDocument.Parse(Received[i < 0 ? Received.Count + i : i].Body).RootElement;

    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken ct)
    {
        var body = request.Content is null ? "" : await request.Content.ReadAsStringAsync(ct);
        Received.Add((request, body));
        var key = $"{request.Method} {request.RequestUri!.AbsolutePath}";
        Answer a;
        if (!_routes.TryGetValue(key, out var answers) || answers.Count == 0)
            a = new Answer(404, new { type = "about:blank", title = "Not Found", status = 404 });
        else
            a = answers.Count > 1 ? answers.Dequeue() : answers.Peek();
        var res = new HttpResponseMessage((HttpStatusCode)a.Status);
        if (a.Json is not null)
            res.Content = new StringContent(JsonSerializer.Serialize(a.Json), Encoding.UTF8, a.Status >= 400 ? "application/problem+json" : "application/json");
        else if (a.Body is not null)
            res.Content = new StringContent(a.Body);
        foreach (var (k, v) in a.Headers ?? new())
            if (!res.Headers.TryAddWithoutValidation(k, v)) { res.Content ??= new StringContent(""); res.Content.Headers.Remove(k); res.Content.Headers.TryAddWithoutValidation(k, v); }
        return res;
    }

    public static object IssuerJson => new Dictionary<string, object>
    {
        ["id"] = "01M4ZPXYG01S1D9JQ8GS4GHR5R", ["country"] = "SV", ["tax_id"] = "06140101001234", ["name"] = "Ejemplo",
        ["establishments"] = Array.Empty<object>(), ["credentials"] = new { }, ["state"] = "TESTING", ["environments"] = Array.Empty<object>(),
        ["logo_supported"] = true, ["created_at"] = "2026-12-01T00:00:00.000Z", ["modified_at"] = "2026-12-01T00:00:00.000Z",
    };

    public static object Doc(string status, string id = "01M4ZPXYG0ZWK89QT1070320GF") => new Dictionary<string, object>
    {
        ["id"] = id, ["country"] = "SV", ["environment"] = "TEST", ["issuer_id"] = "01M4ZPXYG01S1D9JQ8GS4GHR5R", ["type"] = "01",
        ["status"] = status, ["identifiers"] = Array.Empty<object>(), ["warnings"] = Array.Empty<object>(), ["artifact_sha256"] = "35eb",
        ["created_at"] = "2026-12-17T15:04:05.000Z", ["modified_at"] = "2026-12-17T15:04:05.000Z",
    };

    public static object Problem(int status, string type = "about:blank", object? extra = null)
    {
        var p = new Dictionary<string, object> { ["type"] = type, ["title"] = "Error", ["status"] = status };
        if (extra is not null) foreach (var prop in extra.GetType().GetProperties()) p[prop.Name] = prop.GetValue(extra)!;
        return p;
    }
}
