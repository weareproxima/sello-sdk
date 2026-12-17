using System;
using System.Net.Http.Headers;

namespace Sello;

/// <summary>Every error the SDK throws.</summary>
public class SelloException : Exception
{
    /// <inheritdoc/>
    public SelloException(string message, Exception? inner = null) : base(message, inner) { }
}

/// <summary>
/// The platform answered with an error: its status and its problem (RFC 9457), whose <see cref="Type"/> says which
/// one —compare it with <see cref="ProblemTypes"/>— and whose <c>Detail</c> is written for a person, in Spanish.
/// </summary>
public class SelloApiException : SelloException
{
    /// <inheritdoc/>
    public SelloApiException(int statusCode, ApiProblem problem, HttpResponseHeaders? headers)
        : base($"{statusCode} {problem.Title}{(problem.Detail is null ? "" : ": " + problem.Detail)}")
    {
        StatusCode = statusCode;
        Problem = problem;
        Headers = headers;
        if (headers is not null && headers.TryGetValues("X-Flow-ID", out var flow))
            foreach (var f in flow) FlowId = f;
    }

    /// <summary>The HTTP status.</summary>
    public int StatusCode { get; }

    /// <summary>The whole problem, with the members of its type (<c>Findings</c>, <c>DocumentId</c>…).</summary>
    public ApiProblem Problem { get; }

    /// <summary>The problem's type: <c>about:blank</c>, or one of <see cref="ProblemTypes"/>.</summary>
    public string Type => Problem.Type;

    /// <summary>The request's <c>X-Flow-ID</c>: give it to Sello's support.</summary>
    public string? FlowId { get; }

    /// <summary>The answer's headers.</summary>
    public HttpResponseHeaders? Headers { get; }

    /// <summary>Whether the problem is of <paramref name="type"/>, one of <see cref="ProblemTypes"/>.</summary>
    public bool IsProblem(string type) => Problem.Type == type;
}

/// <summary>The platform couldn't be reached, or the connection dropped.</summary>
public class SelloConnectionException : SelloException
{
    /// <inheritdoc/>
    public SelloConnectionException(string message, Exception? inner = null) : base(message, inner) { }
}

/// <summary>The request took longer than its timeout.</summary>
public class SelloTimeoutException : SelloConnectionException
{
    /// <inheritdoc/>
    public SelloTimeoutException(string message, Exception? inner = null) : base(message, inner) { }
}

/// <summary>A webhook's signature doesn't verify: refuse the request.</summary>
public class WebhookVerificationException : SelloException
{
    /// <inheritdoc/>
    public WebhookVerificationException(string message, string reason) : base(message) => Reason = reason;

    /// <summary><c>malformed</c>, <c>expired</c> or <c>mismatch</c>.</summary>
    public string Reason { get; }
}

/// <summary><c>WaitForAsync</c> ran out of time with the document still <c>QUEUED</c>.</summary>
public class WaitTimeoutException : SelloException
{
    /// <inheritdoc/>
    public WaitTimeoutException(Document document) : base($"document {document.Id} is still {document.Status}") => Document = document;

    /// <summary>The document as it was last read.</summary>
    public Document Document { get; }
}
