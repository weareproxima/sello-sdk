using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;

namespace Sello;

/// <summary>How the client is set up.</summary>
public sealed class SelloClientOptions
{
    /// <summary>The platform's API key (<c>sello_test_…</c> or <c>sello_prod_…</c>). Defaults to <c>SELLO_API_KEY</c>.</summary>
    public string? ApiKey { get; set; }

    /// <summary>Defaults to <c>SELLO_BASE_URL</c>, or <c>https://api.sello.tax</c>.</summary>
    public string? BaseUrl { get; set; }

    /// <summary>How long each attempt of a request may take: 60 seconds by default.</summary>
    public TimeSpan Timeout { get; set; } = TimeSpan.FromSeconds(60);

    /// <summary>How many times a failed request is tried again: 2 by default.</summary>
    public int MaxRetries { get; set; } = 2;

    /// <summary>The <see cref="System.Net.Http.HttpClient"/> requests go through; the SDK's own by default.</summary>
    public HttpClient? HttpClient { get; set; }

    /// <summary>Headers sent with every request.</summary>
    public IDictionary<string, string> DefaultHeaders { get; } = new Dictionary<string, string>();
}

/// <summary>What one request takes besides its arguments.</summary>
public sealed class RequestOptions
{
    /// <summary>
    /// The request's <c>Idempotency-Key</c>, where the operation takes one: the same key and body again answer with
    /// what the first one made. The SDK makes one when it's left out, and sends the same one in its retries.
    /// </summary>
    public string? IdempotencyKey { get; set; }

    /// <summary>How long to wait for the tax authority's verdict before answering, up to 10 seconds (<c>Prefer: wait</c>).</summary>
    public TimeSpan? Wait { get; set; }

    /// <summary>The request's <c>X-Flow-ID</c>, to correlate it; the platform makes one otherwise.</summary>
    public string? FlowId { get; set; }

    /// <summary>This request's timeout.</summary>
    public TimeSpan? Timeout { get; set; }

    /// <summary>This request's retries.</summary>
    public int? MaxRetries { get; set; }

    /// <summary>Headers sent with this request.</summary>
    public IDictionary<string, string> Headers { get; } = new Dictionary<string, string>();
}

/// <summary>
/// The client of Sello's e-invoicing platform (<c>api.sello.tax</c>), with an API key of one organization and one
/// environment. Its properties are the platform's resources; it's safe to share.
/// </summary>
public sealed partial class SelloClient : IDisposable
{
    /// <summary>This SDK's version.</summary>
    public const string Version = "0.1.0";

    /// <summary>The platform's URL.</summary>
    public const string DefaultBaseUrl = "https://api.sello.tax";

    private const double MaxRetryAfterSeconds = 60;
    private readonly HttpClient _http;
    private readonly bool _ownsHttp;
    private readonly string _apiKey;
    private readonly string _baseUrl;
    private readonly TimeSpan _timeout;
    private readonly int _maxRetries;
    private readonly IDictionary<string, string> _headers;
    private readonly SemaphoreSlim _issuerLock = new(1, 1);
    private Issuer? _issuer;

    /// <summary>A client with the key <paramref name="apiKey"/>, or <c>SELLO_API_KEY</c>.</summary>
    public SelloClient(string? apiKey = null) : this(new SelloClientOptions { ApiKey = apiKey }) { }

    /// <summary>A client set up as <paramref name="options"/> says.</summary>
    public SelloClient(SelloClientOptions options)
    {
        var key = options.ApiKey ?? System.Environment.GetEnvironmentVariable("SELLO_API_KEY");
        if (string.IsNullOrEmpty(key))
            throw new SelloException("No API key: pass one or set SELLO_API_KEY (sello_test_… or sello_prod_…).");
        _apiKey = key;
        _baseUrl = (options.BaseUrl ?? System.Environment.GetEnvironmentVariable("SELLO_BASE_URL") ?? DefaultBaseUrl).TrimEnd('/');
        _timeout = options.Timeout;
        _maxRetries = options.MaxRetries;
        _headers = new Dictionary<string, string>(options.DefaultHeaders);
        _ownsHttp = options.HttpClient is null;
        _http = options.HttpClient ?? new HttpClient { Timeout = System.Threading.Timeout.InfiniteTimeSpan };
        InitResources();
    }

    /// <summary>The key's environment, by its prefix; null for a key of another form.</summary>
    public SelloEnvironment? Environment => EnvironmentOf(_apiKey);

    /// <summary>The environment of an API key, by its prefix.</summary>
    public static SelloEnvironment? EnvironmentOf(string apiKey) =>
        apiKey.StartsWith("sello_test_", StringComparison.Ordinal) ? SelloEnvironment.Test
        : apiKey.StartsWith("sello_prod_", StringComparison.Ordinal) ? SelloEnvironment.Production
        : default(SelloEnvironment?);

    /// <inheritdoc/>
    public void Dispose()
    {
        if (_ownsHttp) _http.Dispose();
        _issuerLock.Dispose();
    }

    internal async Task<T> RequestAsync<T>(RequestSpec spec, RequestOptions? options, CancellationToken ct)
    {
        using var res = await SendAsync(spec, options, ct).ConfigureAwait(false);
        if (typeof(T) == typeof(FileResponse))
        {
            var data = await res.Content.ReadAsByteArrayAsync(ct).ConfigureAwait(false);
            var file = new FileResponse(data, res.Content.Headers.ContentType?.MediaType ?? "application/octet-stream",
                res.Content.Headers.ContentDisposition?.FileNameStar ?? res.Content.Headers.ContentDisposition?.FileName?.Trim('"'));
            return (T)(object)file;
        }
        var stream = await res.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
        return (await JsonSerializer.DeserializeAsync<T>(stream, SelloJson.Options, ct).ConfigureAwait(false))!;
    }

    internal async Task RequestAsync(RequestSpec spec, RequestOptions? options, CancellationToken ct)
    {
        using var res = await SendAsync(spec, options, ct).ConfigureAwait(false);
    }

    internal Task<Page<T>> PageAsync<T>(RequestSpec spec, RequestOptions? options, CancellationToken ct) =>
        RequestAsync<Page<T>>(spec, options, ct);

    internal async IAsyncEnumerable<T> AutoPageAsync<T>(RequestSpec spec, RequestOptions? options, [EnumeratorCancellation] CancellationToken ct)
    {
        var page = await PageAsync<T>(spec, options, ct).ConfigureAwait(false);
        while (true)
        {
            foreach (var item in page.Items) yield return item;
            if (!page.HasNextPage) yield break;
            page = await PageAsync<T>(spec.WithCursor(page.Next!), options, ct).ConfigureAwait(false);
        }
    }

    internal async Task<Document> WaitForAsync(string documentId, TimeSpan? timeout, RequestOptions? options, CancellationToken ct)
    {
        var deadline = DateTimeOffset.UtcNow + (timeout ?? TimeSpan.FromSeconds(60));
        var interval = TimeSpan.FromSeconds(1);
        while (true)
        {
            var doc = await Documents.RetrieveAsync(documentId, options, ct).ConfigureAwait(false);
            if (doc.Status != DocumentStatus.Queued) return doc;
            if (DateTimeOffset.UtcNow + interval > deadline) throw new WaitTimeoutException(doc);
            await Task.Delay(interval, ct).ConfigureAwait(false);
            interval = TimeSpan.FromTicks(Math.Min(interval.Ticks * 3 / 2, TimeSpan.FromSeconds(10).Ticks));
        }
    }

    private async Task<HttpResponseMessage> SendAsync(RequestSpec spec, RequestOptions? options, CancellationToken ct)
    {
        options ??= new RequestOptions();
        byte[]? payload = null;
        if (spec.Body is not null)
        {
            var node = JsonSerializer.SerializeToNode(spec.Body, spec.Body.GetType(), SelloJson.Options)!.AsObject();
            if (spec.Autofill is not null) await CompleteAsync(spec.Autofill, node, ct).ConfigureAwait(false);
            payload = Encoding.UTF8.GetBytes(node.ToJsonString());
        }
        var idempotencyKey = spec.IdempotencyKey ? options.IdempotencyKey ?? Guid.NewGuid().ToString() : null;
        var url = _baseUrl + spec.Path + spec.QueryString();
        var retries = options.MaxRetries ?? _maxRetries;
        var timeout = options.Timeout ?? _timeout;

        for (var attempt = 0; ; attempt++)
        {
            using var req = new HttpRequestMessage(new HttpMethod(spec.Method), url);
            req.Headers.TryAddWithoutValidation("Authorization", "Bearer " + _apiKey);
            req.Headers.TryAddWithoutValidation("Accept", spec.Accept ?? "application/json");
            req.Headers.TryAddWithoutValidation("User-Agent", "sello-sdk-dotnet/" + Version);
            if (idempotencyKey is not null) req.Headers.TryAddWithoutValidation("Idempotency-Key", idempotencyKey);
            if (spec.Prefer && options.Wait is { } wait)
                req.Headers.TryAddWithoutValidation("Prefer", "wait=" + Math.Max(0, (int)Math.Round(wait.TotalSeconds)).ToString(CultureInfo.InvariantCulture));
            if (options.FlowId is not null) req.Headers.TryAddWithoutValidation("X-Flow-ID", options.FlowId);
            foreach (var (k, v) in _headers.Concat(options.Headers)) { req.Headers.Remove(k); req.Headers.TryAddWithoutValidation(k, v); }
            if (payload is not null)
                req.Content = new ByteArrayContent(payload) { Headers = { ContentType = new MediaTypeHeaderValue("application/json") } };

            using var attemptCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
            attemptCts.CancelAfter(timeout);
            HttpResponseMessage res;
            try
            {
                res = await _http.SendAsync(req, HttpCompletionOption.ResponseContentRead, attemptCts.Token).ConfigureAwait(false);
            }
            catch (Exception e) when (!ct.IsCancellationRequested && (e is HttpRequestException || e is OperationCanceledException))
            {
                if (spec.RetrySafe && attempt < retries)
                {
                    await Task.Delay(Backoff(attempt), ct).ConfigureAwait(false);
                    continue;
                }
                if (e is OperationCanceledException) throw new SelloTimeoutException($"{spec.Method} {spec.Path} timed out", e);
                throw new SelloConnectionException($"{spec.Method} {spec.Path}: {e.Message}", e);
            }
            if (res.IsSuccessStatusCode) return res;

            var error = await ErrorAsync(res, ct).ConfigureAwait(false);
            if (attempt < retries && Retryable((int)res.StatusCode, spec.RetrySafe))
            {
                var after = RetryAfter(res) ?? Backoff(attempt);
                if (after.TotalSeconds <= MaxRetryAfterSeconds)
                {
                    res.Dispose();
                    await Task.Delay(after, ct).ConfigureAwait(false);
                    continue;
                }
            }
            res.Dispose();
            throw error;
        }
    }

    // What the SDK completes from the key's issuer: the country and the issuer, and a batch's idempotency keys.
    private async Task CompleteAsync(string autofill, JsonObject body, CancellationToken ct)
    {
        static bool Missing(JsonObject o, string k) => o[k] is null || o[k]!.GetValueKind() == JsonValueKind.String && o[k]!.GetValue<string>().Length == 0;
        var docs = autofill == "batch" ? body["documents"] as JsonArray : null;
        var needsIssuer = autofill == "document"
            ? Missing(body, "country") || Missing(body, "issuer_id")
            : Missing(body, "country") || (docs?.Any(d => d is JsonObject o && Missing(o, "issuer_id")) ?? false);
        Issuer? issuer = needsIssuer ? await SelfIssuerAsync(ct).ConfigureAwait(false) : null;
        if (issuer is not null && Missing(body, "country")) body["country"] = issuer.Country;
        if (autofill == "document")
        {
            if (issuer is not null && Missing(body, "issuer_id")) body["issuer_id"] = issuer.Id;
            return;
        }
        foreach (var d in docs ?? new JsonArray())
        {
            if (d is not JsonObject o) continue;
            if (issuer is not null && Missing(o, "issuer_id")) o["issuer_id"] = issuer.Id;
            if (Missing(o, "idempotency_key")) o["idempotency_key"] = Guid.NewGuid().ToString();
        }
    }

    private async Task<Issuer> SelfIssuerAsync(CancellationToken ct)
    {
        await _issuerLock.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            return _issuer ??= await Organization.RetrieveIssuerAsync(null, ct).ConfigureAwait(false);
        }
        finally
        {
            _issuerLock.Release();
        }
    }

    internal static async Task<SelloApiException> ErrorAsync(HttpResponseMessage res, CancellationToken ct)
    {
        var text = await res.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        ApiProblem? problem = null;
        try
        {
            problem = JsonSerializer.Deserialize<ApiProblem>(text, SelloJson.Options);
        }
        catch (JsonException)
        {
        }
        var status = (int)res.StatusCode;
        if (problem is null || string.IsNullOrEmpty(problem.Title) && string.IsNullOrEmpty(problem.Type))
            problem = new ApiProblem { Title = res.ReasonPhrase ?? "HTTP " + status, Status = status, Detail = text.Length == 0 ? null : text[..Math.Min(text.Length, 500)] };
        if (string.IsNullOrEmpty(problem.Type)) problem.Type = "about:blank";
        if (problem.Status == 0) problem.Status = status;
        return new SelloApiException(status, problem, res.Headers);
    }

    // 429 always —nothing was done—, the rest only for what's safe to send again.
    private static bool Retryable(int status, bool safe) => status == 429 || safe && (status == 408 || status >= 500);

    // 0.5 s, 1 s, 2 s… up to 8 s, with jitter.
    internal static TimeSpan Backoff(int attempt) =>
        TimeSpan.FromSeconds(Math.Min(0.5 * Math.Pow(2, attempt), 8) * (0.75 + Random.Shared.NextDouble() * 0.25));

    internal static TimeSpan? RetryAfter(HttpResponseMessage res)
    {
        var ra = res.Headers.RetryAfter;
        if (ra?.Delta is { } delta) return delta;
        if (ra?.Date is { } date) return date - DateTimeOffset.UtcNow < TimeSpan.Zero ? TimeSpan.Zero : date - DateTimeOffset.UtcNow;
        return null;
    }
}

/// <summary>A request as the generated resources describe it.</summary>
internal sealed record RequestSpec(string Method, string Path)
{
    public List<KeyValuePair<string, string>> Query { get; init; } = new();
    public object? Body { get; init; }
    public bool IdempotencyKey { get; init; }
    public bool Prefer { get; init; }
    public string? Accept { get; init; }
    public bool RetrySafe { get; init; }
    public string? Autofill { get; init; }

    public string QueryString() =>
        Query.Count == 0 ? "" : "?" + string.Join("&", Query.Select(kv => Uri.EscapeDataString(kv.Key) + "=" + Uri.EscapeDataString(kv.Value)));

    public RequestSpec WithCursor(string cursor) =>
        this with { Query = Query.Where(kv => kv.Key != "cursor").Append(new("cursor", cursor)).ToList() };
}

/// <summary>Builds a query from the members that are set.</summary>
internal static class Query
{
    public static void Add(List<KeyValuePair<string, string>> q, string name, string? v)
    {
        if (!string.IsNullOrEmpty(v)) q.Add(new(name, v));
    }

    public static void Add<T>(List<KeyValuePair<string, string>> q, string name, T? v) where T : struct, IStringEnum<T>
    {
        if (v is { } e) q.Add(new(name, e.Value));
    }

    public static void Add(List<KeyValuePair<string, string>> q, string name, int? v)
    {
        if (v is { } i) q.Add(new(name, i.ToString(CultureInfo.InvariantCulture)));
    }

    public static void Add(List<KeyValuePair<string, string>> q, string name, bool? v)
    {
        if (v is { } b) q.Add(new(name, b ? "true" : "false"));
    }

    public static void Add(List<KeyValuePair<string, string>> q, string name, DateTimeOffset? v)
    {
        if (v is { } t) q.Add(new(name, t.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'", CultureInfo.InvariantCulture)));
    }

    public static void Add<T>(List<KeyValuePair<string, string>> q, string name, IEnumerable<T>? vs, bool comma) where T : struct, IStringEnum<T>
    {
        if (vs is null) return;
        var values = vs.Select(v => v.Value).ToList();
        if (values.Count == 0) return;
        if (comma) q.Add(new(name, string.Join(",", values)));
        else values.ForEach(v => q.Add(new(name, v)));
    }
}

/// <summary>One page of a list: its items and where the next one starts.</summary>
public sealed class Page<T>
{
    /// <summary>Its items.</summary>
    [System.Text.Json.Serialization.JsonPropertyName("items")]
    public List<T> Items { get; set; } = new();

    /// <summary>The next page's cursor; null on the last page.</summary>
    [System.Text.Json.Serialization.JsonPropertyName("next")]
    public string? Next { get; set; }

    /// <summary>Whether there's a page after this one.</summary>
    public bool HasNextPage => !string.IsNullOrEmpty(Next);
}

/// <summary>A file the platform answered with: a document's PDF, its fiscal file, the authority's answer…</summary>
public sealed record FileResponse(byte[] Data, string ContentType, string? FileName)
{
    /// <summary>Its bytes as UTF-8 text: the JSON or the XML of a fiscal file.</summary>
    public string Text() => Encoding.UTF8.GetString(Data);

    /// <summary>Its JSON, for the files that are JSON.</summary>
    public JsonNode? Json() => JsonNode.Parse(Data);
}
