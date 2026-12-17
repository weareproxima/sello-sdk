using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace Sello.Chat;

/// <summary>How the chat's client is set up.</summary>
public sealed class SelloChatClientOptions
{
    /// <summary>
    /// A personal API key of Sello Chat Pro or Equipo (<c>sello_…</c>). Defaults to <c>SELLO_CHAT_API_KEY</c>; without
    /// one, the requests are a visitor's, with a visitor's quota.
    /// </summary>
    public string? ApiKey { get; set; }

    /// <summary>Defaults to <c>SELLO_CHAT_BASE_URL</c>, or <c>https://api.chat.sello.tax</c>.</summary>
    public string? BaseUrl { get; set; }

    /// <summary>How long a request may take until its answer starts: 60 seconds by default.</summary>
    public TimeSpan Timeout { get; set; } = TimeSpan.FromSeconds(60);

    /// <summary>How many times a request refused for the quota (429) or unavailable (503) is tried again: 2 by default.</summary>
    public int MaxRetries { get; set; } = 2;

    /// <summary>The <see cref="System.Net.Http.HttpClient"/> requests go through; the SDK's own by default.</summary>
    public HttpClient? HttpClient { get; set; }
}

/// <summary>One event of an answer, as the server streams it. Match it by its type: <see cref="TokenEvent"/>…</summary>
public abstract class ChatEvent
{
    private protected ChatEvent(string name) => Name = name;

    /// <summary>The event's name in the stream: <c>question</c>, <c>token</c>, <c>done</c>…</summary>
    public string Name { get; }
}

/// <summary>The question as the server read it, first.</summary>
public sealed class QuestionEvent(AskedQuestion question) : ChatEvent("question")
{
    /// <summary>The question; its id rates the answer.</summary>
    public AskedQuestion Question { get; } = question;
}

/// <summary>The review of the document the question carried (a DTE in JSON, another country's in XML).</summary>
public sealed class ValidationEvent(Validation validation) : ChatEvent("validation")
{
    /// <summary>The review.</summary>
    public Validation Validation { get; } = validation;
}

/// <summary>The paragraphs the answer may cite, by their key (<c>F3</c>, <c>V1</c>).</summary>
public sealed class FragmentsEvent(Dictionary<string, Fragment> fragments) : ChatEvent("fragments")
{
    /// <summary>The paragraphs.</summary>
    public Dictionary<string, Fragment> Fragments { get; } = fragments;
}

/// <summary>A piece of the answer's text, in Markdown.</summary>
public sealed class TokenEvent(string text) : ChatEvent("token")
{
    /// <summary>The piece.</summary>
    public string Text { get; } = text;
}

/// <summary>What the answer took.</summary>
public sealed class MetricsEvent(Metrics metrics) : ChatEvent("metrics")
{
    /// <summary>The metrics.</summary>
    public Metrics Metrics { get; } = metrics;
}

/// <summary>Questions the documentation answers, to ask next.</summary>
public sealed class RelatedEvent(Related related) : ChatEvent("related")
{
    /// <summary>The questions.</summary>
    public Related Related { get; } = related;
}

/// <summary>The verifier's verdict on each cited claim.</summary>
public sealed class CitationsEvent(Citations citations) : ChatEvent("citations")
{
    /// <summary>The verdicts.</summary>
    public Citations Citations { get; } = citations;
}

/// <summary>The answer is done: the last event.</summary>
public sealed class DoneEvent() : ChatEvent("done");

/// <summary>An event this version doesn't know: take it as it comes, or ignore it.</summary>
public sealed class UnknownEvent(string name, string data) : ChatEvent(name)
{
    /// <summary>Its data, as it came.</summary>
    public string Data { get; } = data;
}

/// <summary>A whole answer: what <see cref="SelloChatClient.AskAsync(Question, CancellationToken)"/> collects of its events.</summary>
public sealed class Answer
{
    /// <summary>The question's id: what <see cref="SelloChatClient.RateAsync"/> takes.</summary>
    public string Id { get; init; } = default!;

    /// <summary>The question as the server read it.</summary>
    public AskedQuestion Question { get; init; } = default!;

    /// <summary>The answer, in Markdown; it cites as <c>[F3]</c> or <c>[V1]</c>, the keys of <see cref="Fragments"/>.</summary>
    public string Text { get; init; } = "";

    /// <summary>The paragraphs it may cite, by their key.</summary>
    public Dictionary<string, Fragment> Fragments { get; init; } = new();

    /// <summary>Only when the question carried a document.</summary>
    public Validation? Validation { get; init; }

    /// <summary>What the answer took.</summary>
    public Metrics? Metrics { get; init; }

    /// <summary>Questions the documentation answers, to ask next.</summary>
    public Related? Related { get; init; }

    /// <summary>The verifier's verdict on each cited claim.</summary>
    public Citations? Citations { get; init; }
}

/// <summary>The answer failed: the message is the server's sentence for the person, in Spanish.</summary>
public class ChatAnswerException : SelloException
{
    /// <inheritdoc/>
    public ChatAnswerException(string message) : base(message) { }
}

/// <summary>
/// The client of Sello Chat (<c>api.chat.sello.tax</c>): answers about electronic invoicing, citing the official
/// documentation. It's safe to share.
/// </summary>
/// <example>
/// <code>
/// using var chat = new SelloChatClient();
/// var answer = await chat.AskAsync("¿Cuándo vence un DTE en contingencia?", jurisdiction: "SV");
/// </code>
/// </example>
public sealed class SelloChatClient : IDisposable
{
    /// <summary>Sello Chat's URL.</summary>
    public const string DefaultBaseUrl = "https://api.chat.sello.tax";

    private const double MaxRetryAfterSeconds = 60;
    private readonly HttpClient _http;
    private readonly bool _ownsHttp;
    private readonly string? _apiKey;
    private readonly string _baseUrl;
    private readonly TimeSpan _timeout;
    private readonly int _maxRetries;

    /// <summary>A client with the key <paramref name="apiKey"/>, or <c>SELLO_CHAT_API_KEY</c>, or none.</summary>
    public SelloChatClient(string? apiKey = null) : this(new SelloChatClientOptions { ApiKey = apiKey }) { }

    /// <summary>A client set up as <paramref name="options"/> says.</summary>
    public SelloChatClient(SelloChatClientOptions options)
    {
        var key = options.ApiKey ?? System.Environment.GetEnvironmentVariable("SELLO_CHAT_API_KEY");
        _apiKey = string.IsNullOrEmpty(key) ? null : key;
        _baseUrl = (options.BaseUrl ?? System.Environment.GetEnvironmentVariable("SELLO_CHAT_BASE_URL") ?? DefaultBaseUrl).TrimEnd('/');
        _timeout = options.Timeout;
        _maxRetries = options.MaxRetries;
        _ownsHttp = options.HttpClient is null;
        _http = options.HttpClient ?? new HttpClient { Timeout = System.Threading.Timeout.InfiniteTimeSpan };
    }

    /// <inheritdoc/>
    public void Dispose()
    {
        if (_ownsHttp) _http.Dispose();
    }

    /// <summary>
    /// The answer's events as the server streams them: the question, the paragraphs it read, each piece of the text,
    /// the metrics… until <see cref="DoneEvent"/>. A failed answer throws <see cref="ChatAnswerException"/>.
    /// </summary>
    public async IAsyncEnumerable<ChatEvent> StreamAsync(Question question, [EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        using var res = await SendAsync(HttpMethod.Post, "/questions", question, "text/event-stream", cancellationToken).ConfigureAwait(false);
        using var body = await res.Content.ReadAsStreamAsync(cancellationToken).ConfigureAwait(false);
        using var reader = new StreamReader(body, Encoding.UTF8);
        string? name = null;
        var data = new StringBuilder();
        var lines = 0;
        while (await reader.ReadLineAsync(cancellationToken).ConfigureAwait(false) is { } line)
        {
            if (line.Length > 0)
            {
                if (line.StartsWith("event:", StringComparison.Ordinal)) name = line[6..].TrimStart();
                else if (line.StartsWith("data:", StringComparison.Ordinal))
                {
                    if (lines++ > 0) data.Append('\n');
                    var from = line.Length > 5 && line[5] == ' ' ? 6 : 5;
                    data.Append(line, from, line.Length - from);
                }
                continue;
            }
            if (lines == 0 && name is null) continue;
            var e = Event(name ?? "message", data.ToString());
            name = null;
            data.Clear();
            lines = 0;
            yield return e;
            if (e is DoneEvent) yield break;
        }
    }

    /// <summary>The whole answer to <paramref name="question"/>, once it's done.</summary>
    public async Task<Answer> AskAsync(Question question, CancellationToken cancellationToken = default)
    {
        AskedQuestion? asked = null;
        var text = new StringBuilder();
        var fragments = new Dictionary<string, Fragment>();
        Validation? validation = null;
        Metrics? metrics = null;
        Related? related = null;
        Citations? citations = null;
        await foreach (var e in StreamAsync(question, cancellationToken).ConfigureAwait(false))
        {
            switch (e)
            {
                case QuestionEvent q: asked = q.Question; break;
                case TokenEvent t: text.Append(t.Text); break;
                case FragmentsEvent f:
                    foreach (var (k, v) in f.Fragments) fragments[k] = v;
                    break;
                case ValidationEvent v: validation = v.Validation; break;
                case MetricsEvent m: metrics = m.Metrics; break;
                case RelatedEvent r: related = r.Related; break;
                case CitationsEvent c: citations = c.Citations; break;
            }
        }
        if (asked is null) throw new SelloConnectionException("the answer ended before its question");
        return new Answer
        {
            Id = asked.Id, Question = asked, Text = text.ToString(), Fragments = fragments,
            Validation = validation, Metrics = metrics, Related = related, Citations = citations,
        };
    }

    /// <summary>The whole answer to <paramref name="question"/>, about the documentation of <paramref name="jurisdiction"/> (<c>SV</c>, <c>CR</c>…).</summary>
    public Task<Answer> AskAsync(string question, string? jurisdiction = null, CancellationToken cancellationToken = default) =>
        AskAsync(new Question { QuestionValue = question, Jurisdiction = jurisdiction }, cancellationToken);

    /// <summary>The countries, their documentation, versions and example questions the server answers about.</summary>
    public Task<Configuration> GetConfigurationAsync(CancellationToken cancellationToken = default) =>
        JsonAsync<Configuration>(HttpMethod.Get, "/configuration", cancellationToken);

    /// <summary>Questions a document of the documentation answers, for whoever names it (<c>@slug</c>) without asking anything.</summary>
    public Task<DocumentSuggestions> GetSuggestionsAsync(string slug, CancellationToken cancellationToken = default) =>
        JsonAsync<DocumentSuggestions>(HttpMethod.Get, "/documents/" + Uri.EscapeDataString(slug) + "/suggestions", cancellationToken);

    /// <summary>Rates an answer: its <c>Id</c> is the question's, as <see cref="Answer.Id"/> has it.</summary>
    public async Task RateAsync(Rating rating, CancellationToken cancellationToken = default)
    {
        using var res = await SendAsync(HttpMethod.Post, "/ratings", rating, "application/json", cancellationToken).ConfigureAwait(false);
    }

    private static ChatEvent Event(string name, string data) => name switch
    {
        "question" => new QuestionEvent(Parse<AskedQuestion>(data)),
        "validation" => new ValidationEvent(Parse<Validation>(data)),
        "fragments" => new FragmentsEvent(Parse<Dictionary<string, Fragment>>(data)),
        "token" => new TokenEvent(data),
        "metrics" => new MetricsEvent(Parse<Metrics>(data)),
        "related" => new RelatedEvent(Parse<Related>(data)),
        "citations" => new CitationsEvent(Parse<Citations>(data)),
        "done" => new DoneEvent(),
        "fail" => throw new ChatAnswerException(data),
        _ => new UnknownEvent(name, data),
    };

    private static T Parse<T>(string data) =>
        JsonSerializer.Deserialize<T>(data, SelloJson.Options) ?? throw new SelloConnectionException($"an event without data: {typeof(T).Name}");

    private async Task<T> JsonAsync<T>(HttpMethod method, string path, CancellationToken ct)
    {
        using var res = await SendAsync(method, path, null, "application/json", ct).ConfigureAwait(false);
        var stream = await res.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
        return (await JsonSerializer.DeserializeAsync<T>(stream, SelloJson.Options, ct).ConfigureAwait(false))!;
    }

    // Answers with the response once its headers came: the timeout bounds only that wait, not an answer's stream.
    private async Task<HttpResponseMessage> SendAsync(HttpMethod method, string path, object? body, string accept, CancellationToken ct)
    {
        var payload = body is null ? null : JsonSerializer.SerializeToUtf8Bytes(body, body.GetType(), SelloJson.Options);
        for (var attempt = 0; ; attempt++)
        {
            using var req = new HttpRequestMessage(method, _baseUrl + path);
            if (_apiKey is not null) req.Headers.TryAddWithoutValidation("Authorization", "Bearer " + _apiKey);
            req.Headers.TryAddWithoutValidation("Accept", accept);
            req.Headers.TryAddWithoutValidation("User-Agent", "sello-sdk-dotnet/" + SelloClient.Version);
            if (payload is not null)
                req.Content = new ByteArrayContent(payload) { Headers = { ContentType = new MediaTypeHeaderValue("application/json") } };

            using var timer = new CancellationTokenSource(_timeout);
            using var linked = CancellationTokenSource.CreateLinkedTokenSource(ct, timer.Token);
            HttpResponseMessage res;
            try
            {
                res = await _http.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, linked.Token).ConfigureAwait(false);
            }
            catch (OperationCanceledException e) when (!ct.IsCancellationRequested)
            {
                throw new SelloTimeoutException($"{method} {path} timed out", e);
            }
            catch (HttpRequestException e)
            {
                throw new SelloConnectionException($"{method} {path}: {e.Message}", e);
            }
            if (res.IsSuccessStatusCode) return res;

            var error = await SelloClient.ErrorAsync(res, ct).ConfigureAwait(false);
            // Nothing was answered nor charged: the quota, or the server unavailable.
            if (attempt < _maxRetries && (res.StatusCode == HttpStatusCode.TooManyRequests || res.StatusCode == HttpStatusCode.ServiceUnavailable))
            {
                var after = SelloClient.RetryAfter(res) ?? SelloClient.Backoff(attempt);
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
}
