using System.Text.Json;
using Sello.Chat;
using Xunit;

namespace Sello.Tests;

public class ChatTests
{
    private static readonly JsonElement Fixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "chat.json"))).RootElement;
    private static string Fixture(string name) => Fixtures.GetProperty(name).GetString()!;
    private static readonly Dictionary<string, string> Sse = new() { ["Content-Type"] = "text/event-stream" };

    private static (FakePlatform, SelloChatClient) Chat(string? key = "sello_key")
    {
        var fake = new FakePlatform();
        return (fake, new SelloChatClient(new SelloChatClientOptions { ApiKey = key ?? "", BaseUrl = "https://chat.sello.test", HttpClient = new HttpClient(fake) }));
    }

    [Fact]
    public async Task AnAnswerWhole()
    {
        var (fake, chat) = Chat();
        fake.On("POST", "/questions", new FakePlatform.Answer(Body: Fixture("answer"), Headers: Sse));
        var answer = await chat.AskAsync("¿Por qué me rechazaron este e-CF?", jurisdiction: "DO");
        Assert.Equal(Fixture("answer_text"), answer.Text);
        Assert.Equal(Fixtures.GetProperty("answer_fragments").EnumerateArray().Select(f => f.GetString()!), answer.Fragments.Keys.Order());
        Assert.Equal(answer.Question.Id, answer.Id);
        Assert.NotNull(answer.Validation);
        Assert.NotNull(answer.Citations);
        Assert.NotNull(answer.Metrics);
        var (req, body) = fake.Received[0];
        Assert.Equal("text/event-stream", req.Headers.Accept.ToString());
        Assert.Equal("Bearer sello_key", req.Headers.Authorization?.ToString());
        Assert.Equal("""{"question":"¿Por qué me rechazaron este e-CF?","jurisdiction":"DO"}""", JsonSerializer.Serialize(JsonDocument.Parse(body).RootElement, new JsonSerializerOptions { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping }));
    }

    [Fact]
    public async Task ItsEventsAsTheyCome()
    {
        var (fake, chat) = Chat();
        fake.On("POST", "/questions", new FakePlatform.Answer(Body: Fixture("answer"), Headers: Sse));
        var names = new List<string>();
        await foreach (var e in chat.StreamAsync(new Question { QuestionValue = "x" }))
        {
            names.Add(e.Name);
            if (e is TokenEvent t) Assert.Equal(Fixture("answer_text"), t.Text);
        }
        Assert.Equal(new[] { "question", "validation", "fragments", "token", "metrics", "citations", "done" }, names);
    }

    [Fact]
    public async Task AnAnswerThatFails()
    {
        var (fake, chat) = Chat();
        fake.On("POST", "/questions", new FakePlatform.Answer(Body: Fixture("fail"), Headers: Sse));
        var e = await Assert.ThrowsAsync<ChatAnswerException>(() => chat.AskAsync("x"));
        Assert.Equal(Fixture("fail_message"), e.Message);
    }

    [Fact]
    public async Task TheQuotaRetriedAndThenRefused()
    {
        var (fake, chat) = Chat();
        var quota = new FakePlatform.Answer(429, FakePlatform.Problem(429, "https://sello.tax/problems/quota-exceeded"), Headers: new() { ["Retry-After"] = "0" });
        fake.On("POST", "/questions", quota, new FakePlatform.Answer(Body: Fixture("answer"), Headers: Sse));
        Assert.Equal(Fixture("answer_text"), (await chat.AskAsync("x")).Text);
        fake.On("POST", "/questions", quota);
        var e = await Assert.ThrowsAsync<SelloApiException>(() => chat.AskAsync("x"));
        Assert.Equal(429, e.StatusCode);
        Assert.True(e.IsProblem("https://sello.tax/problems/quota-exceeded"));
        Assert.Equal(5, fake.Received.Count);
    }

    [Fact]
    public async Task AVisitorTheConfigurationSuggestionsAndARating()
    {
        var (fake, visitor) = Chat(key: null);
        fake.On("GET", "/configuration", new FakePlatform.Answer(Json: new { jurisdictions = Array.Empty<object>() }));
        fake.On("GET", "/documents/sv-mh%2Fx/suggestions", new FakePlatform.Answer(Json: new { slug = "sv-mh/x", title = "X", questions = new[] { "¿De qué trata este documento?" } }));
        fake.On("POST", "/ratings", new FakePlatform.Answer(204));
        Assert.Empty((await visitor.GetConfigurationAsync()).Jurisdictions);
        Assert.Null(fake.Received[0].Request.Headers.Authorization);
        Assert.Single((await visitor.GetSuggestionsAsync("sv-mh/x")).Questions);
        await visitor.RateAsync(new Rating { Id = "Q1", Question = "x", Helpful = true });
        Assert.Equal("""{"id":"Q1","question":"x","helpful":true}""", fake.Received[^1].Body);
    }
}
