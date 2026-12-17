using System.Text.RegularExpressions;
using Xunit;
using static Sello.Tests.FakePlatform;

namespace Sello.Tests;

public class ClientTests
{
    private static readonly Regex Uuid = new("^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$");
    private readonly FakePlatform _platform = new();
    private readonly SelloClient _sello;

    public ClientTests() => _sello = _platform.Client();

    private static string? Header(HttpRequestMessage r, string name) =>
        r.Headers.TryGetValues(name, out var v) ? string.Join(",", v) : null;

    [Fact]
    public async Task TheKeyAndTheEnvironment()
    {
        _platform.On("GET", "/issuers/self", new Answer(Json: IssuerJson));
        await _sello.Organization.RetrieveIssuerAsync(new RequestOptions { FlowId = "flow-1" });
        var r = _platform.Received[0].Request;
        Assert.Equal($"Bearer {Key}", Header(r, "Authorization"));
        Assert.StartsWith("sello-sdk-dotnet/", Header(r, "User-Agent"));
        Assert.Equal("flow-1", Header(r, "X-Flow-ID"));
        Assert.Equal(SelloEnvironment.Test, _sello.Environment);
        Assert.Equal(SelloEnvironment.Production, SelloClient.EnvironmentOf("sello_prod_x"));
    }

    [Fact]
    public async Task EmittingCompletesTheIssuerOnce()
    {
        _platform.On("GET", "/issuers/self", new Answer(Json: IssuerJson));
        _platform.On("POST", "/documents", new Answer(201, Doc("ACCEPTED")));
        var body = new CreateDocument { Content = new { a = 1 } };
        await _sello.Documents.CreateAsync(body, new RequestOptions { Wait = TimeSpan.FromSeconds(5) });
        await _sello.Documents.CreateAsync(body);
        Assert.Null(body.Country);
        Assert.Single(_platform.Received, x => x.Request.RequestUri!.AbsolutePath == "/issuers/self");
        var posts = _platform.Received.Select((x, i) => (x, i)).Where(p => p.x.Request.Method == HttpMethod.Post).ToList();
        var sent = _platform.Body(posts[0].i);
        Assert.Equal("SV", sent.GetProperty("country").GetString());
        Assert.Equal("01M4ZPXYG01S1D9JQ8GS4GHR5R", sent.GetProperty("issuer_id").GetString());
        Assert.Equal(1, sent.GetProperty("content").GetProperty("a").GetInt32());
        Assert.Equal("wait=5", Header(posts[0].x.Request, "Prefer"));
        Assert.Null(Header(posts[1].x.Request, "Prefer"));
        Assert.Matches(Uuid, Header(posts[0].x.Request, "Idempotency-Key"));
        Assert.NotEqual(Header(posts[0].x.Request, "Idempotency-Key"), Header(posts[1].x.Request, "Idempotency-Key"));
    }

    [Fact]
    public async Task A503IsRetriedWithTheSameKey()
    {
        _platform.On("POST", "/documents",
            new Answer(503, Problem(503), Headers: new() { ["Retry-After"] = "0" }),
            new Answer(201, Doc("ACCEPTED")));
        var d = await _sello.Documents.CreateAsync(new CreateDocument { Country = "SV", IssuerId = "X", Content = new { } }, new RequestOptions { IdempotencyKey = "mine" });
        Assert.Equal(DocumentStatus.Accepted, d.Status);
        Assert.Equal(new[] { "mine", "mine" }, _platform.Received.Select(r => Header(r.Request, "Idempotency-Key")));
    }

    [Fact]
    public async Task ABatchIsCompleted()
    {
        _platform.On("GET", "/issuers/self", new Answer(Json: IssuerJson));
        _platform.On("POST", "/document-batches", new Answer(207, new { id = "B", items = Array.Empty<object>() }));
        await _sello.DocumentBatches.CreateAsync(new CreateDocumentBatch
        {
            Documents = { new BatchDocument { Content = new { } }, new BatchDocument { Content = new { }, IdempotencyKey = "k2" } },
        });
        var sent = _platform.Body(-1);
        Assert.Equal("SV", sent.GetProperty("country").GetString());
        var docs = sent.GetProperty("documents");
        Assert.Equal("01M4ZPXYG01S1D9JQ8GS4GHR5R", docs[0].GetProperty("issuer_id").GetString());
        Assert.Matches(Uuid, docs[0].GetProperty("idempotency_key").GetString());
        Assert.Equal("k2", docs[1].GetProperty("idempotency_key").GetString());
    }

    [Fact]
    public async Task WaitFor()
    {
        _platform.On("GET", "/documents/D", new Answer(Json: Doc("QUEUED", "D")), new Answer(Json: Doc("ACCEPTED", "D")));
        Assert.Equal(DocumentStatus.Accepted, (await _sello.Documents.WaitForAsync("D")).Status);
        _platform.On("GET", "/documents/Q", new Answer(Json: Doc("QUEUED", "Q")));
        var e = await Assert.ThrowsAsync<WaitTimeoutException>(() => _sello.Documents.WaitForAsync("Q", TimeSpan.FromMilliseconds(50)));
        Assert.Equal("Q", e.Document.Id);
    }

    [Fact]
    public async Task AProblem()
    {
        _platform.On("POST", "/documents", new Answer(400, Problem(400, ProblemTypes.InvalidDocument, new
        {
            detail = "El documento tiene errores.",
            findings = new[] { new { field = "resumen", severity = "ERROR", message = "Falta.", source = "SCHEMA" } },
        }), Headers: new() { ["X-Flow-ID"] = "flow-9" }));
        var e = await Assert.ThrowsAsync<SelloApiException>(() => _sello.Documents.CreateAsync(new CreateDocument { Country = "SV", IssuerId = "X", Content = new { } }));
        Assert.Equal(400, e.StatusCode);
        Assert.True(e.IsProblem(ProblemTypes.InvalidDocument));
        Assert.Equal("resumen", e.Problem.Findings![0].Field);
        Assert.Equal(FindingSeverity.Error, e.Problem.Findings[0].Severity);
        Assert.Equal("flow-9", e.FlowId);
        Assert.Equal("El documento tiene errores.", e.Problem.Detail);
        Assert.Single(_platform.Received);
    }

    [Fact]
    public async Task WhatIsntRetried()
    {
        _platform.On("POST", "/documents/D/cancellations", new Answer(409, Problem(409, ProblemTypes.DocumentNotCancellable)));
        var conflict = await Assert.ThrowsAsync<SelloApiException>(() => _sello.Documents.CancelAsync("D", new CancelDocument { Reason = "x" }));
        Assert.True(conflict.IsProblem(ProblemTypes.DocumentNotCancellable));
        _platform.On("POST", "/integrations", new Answer(500, Problem(500)));
        await Assert.ThrowsAsync<SelloApiException>(() => _sello.Integrations.CreateAsync(new CreateIntegration { Type = IntegrationType.Webhook }));
        Assert.Equal(2, _platform.Received.Count);
        _platform.On("GET", "/integrations/I", new Answer(500, Problem(500)));
        await Assert.ThrowsAsync<SelloApiException>(() => _sello.Integrations.RetrieveAsync("I", new RequestOptions { MaxRetries = 1 }));
        Assert.Equal(4, _platform.Received.Count);
        _platform.On("POST", "/integrations", new Answer(429, Problem(429), Headers: new() { ["Retry-After"] = "3600" }));
        var limited = await Assert.ThrowsAsync<SelloApiException>(() => _sello.Integrations.CreateAsync(new CreateIntegration { Type = IntegrationType.Webhook }));
        Assert.Equal(429, limited.StatusCode);
        Assert.Equal(5, _platform.Received.Count);
        _platform.On("GET", "/issuers/self", new Answer(502, Body: "<html>bad gateway</html>"));
        var bad = await Assert.ThrowsAsync<SelloApiException>(() => _sello.Organization.RetrieveIssuerAsync(new RequestOptions { MaxRetries = 0 }));
        Assert.Equal((502, "about:blank"), (bad.StatusCode, bad.Type));
    }

    [Fact]
    public async Task PagesAndFiles()
    {
        _platform.On("GET", "/documents",
            new Answer(Json: new { items = new[] { Doc("ACCEPTED", "A"), Doc("ACCEPTED", "B") }, next = "c2" }),
            new Answer(Json: new { items = new[] { Doc("REJECTED", "C") } }));
        var ids = new List<string>();
        await foreach (var d in _sello.Documents.ListAutoPagingAsync(new DocumentsListParams { Status = new[] { DocumentStatus.Accepted, DocumentStatus.Rejected }, Limit = 2 }))
            ids.Add(d.Id);
        Assert.Equal(new[] { "A", "B", "C" }, ids);
        var first = _platform.Received[0].Request.RequestUri!.Query;
        var second = _platform.Received[1].Request.RequestUri!.Query;
        Assert.Contains("status=ACCEPTED%2CREJECTED", first);
        Assert.DoesNotContain("cursor", first);
        Assert.Contains("cursor=c2", second);
        Assert.Contains("limit=2", second);

        _platform.On("GET", "/documents/D", new Answer(Body: "%PDF", Headers: new() { ["Content-Type"] = "application/pdf", ["Content-Disposition"] = "attachment; filename=\"DTE-01.pdf\"" }));
        var pdf = await _sello.Documents.RetrievePdfAsync("D");
        Assert.Equal("application/pdf", Header(_platform.Received[^1].Request, "Accept"));
        Assert.Equal(("application/pdf", "DTE-01.pdf", "%PDF"), (pdf.ContentType, pdf.FileName, pdf.Text()));
        _platform.On("GET", "/documents/a%2Fb/fiscal-file", new Answer(Json: new { firmaElectronica = "x" }));
        Assert.Equal("x", (await _sello.Documents.RetrieveFiscalFileAsync("a/b")).Json()!["firmaElectronica"]!.GetValue<string>());
        _platform.On("DELETE", "/integrations/I", new Answer(204));
        await _sello.Integrations.DeleteAsync("I");
    }

    [Fact]
    public async Task ANullMemberIsSent()
    {
        _platform.On("PATCH", "/integrations/I", new Answer(Json: new { id = "I", type = "STORAGE", environment = "TEST", state = "ACTIVE", created_at = "2026-12-17T15:04:05.000Z", modified_at = "2026-12-17T15:04:05.000Z" }));
        await _sello.Integrations.UpdateAsync("I", new UpdateIntegration { Storage = new UpdateIntegrationStorage { Prefix = Optional<string>.Null, Bucket = "b" } });
        Assert.Equal("""{"storage":{"bucket":"b","prefix":null}}""", _platform.Received[0].Body);
    }
}
