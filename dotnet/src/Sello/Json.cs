using System;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace Sello;

/// <summary>How the SDK writes and reads the API's JSON.</summary>
public static class SelloJson
{
    /// <summary>The options of every request and answer: members left out when null.</summary>
    public static JsonSerializerOptions Options { get; } = new()
    {
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };
}

/// <summary>A string enum of the API: its known values, and any other it answers with.</summary>
public interface IStringEnum<TSelf> where TSelf : struct, IStringEnum<TSelf>
{
    /// <summary>The value as the API writes it.</summary>
    string Value { get; }

    /// <summary>The enum's value <paramref name="value"/>.</summary>
    static abstract TSelf From(string value);
}

/// <summary>Writes and reads an <see cref="IStringEnum{TSelf}"/> as its string.</summary>
public sealed class StringEnumConverter<T> : JsonConverter<T> where T : struct, IStringEnum<T>
{
    /// <inheritdoc/>
    public override T Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options) =>
        T.From(reader.GetString() ?? throw new JsonException($"{typeof(T).Name} can't be null"));

    /// <inheritdoc/>
    public override void Write(Utf8JsonWriter writer, T value, JsonSerializerOptions options) =>
        writer.WriteStringValue(value.Value);
}

/// <summary>
/// A member a merge patch may leave out, set to null —to clear it— or set to a value. Its default is left out.
/// </summary>
[JsonConverter(typeof(OptionalConverterFactory))]
public readonly struct Optional<T>
{
    private Optional(T? value, bool isSet)
    {
        Value = value;
        IsSet = isSet;
    }

    /// <summary>Whether it's sent: null or a value.</summary>
    public bool IsSet { get; }

    /// <summary>Its value; null when it's sent as null.</summary>
    public T? Value { get; }

    /// <summary>Sent as null.</summary>
    public static Optional<T> Null => new(default, true);

    /// <summary>Sent as <paramref name="value"/>.</summary>
    public static Optional<T> Of(T value) => new(value, true);

    /// <summary>Sent as <paramref name="value"/>.</summary>
    public static implicit operator Optional<T>(T value) => Of(value);
}

/// <summary>Makes the converter of each <see cref="Optional{T}"/>.</summary>
public sealed class OptionalConverterFactory : JsonConverterFactory
{
    /// <inheritdoc/>
    public override bool CanConvert(Type typeToConvert) =>
        typeToConvert.IsGenericType && typeToConvert.GetGenericTypeDefinition() == typeof(Optional<>);

    /// <inheritdoc/>
    public override JsonConverter CreateConverter(Type typeToConvert, JsonSerializerOptions options) =>
        (JsonConverter)Activator.CreateInstance(typeof(OptionalConverter<>).MakeGenericType(typeToConvert.GetGenericArguments()[0]))!;

    private sealed class OptionalConverter<T> : JsonConverter<Optional<T>>
    {
        public override bool HandleNull => true;

        public override Optional<T> Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options) =>
            reader.TokenType == JsonTokenType.Null ? Optional<T>.Null : Optional<T>.Of(JsonSerializer.Deserialize<T>(ref reader, options)!);

        public override void Write(Utf8JsonWriter writer, Optional<T> value, JsonSerializerOptions options)
        {
            if (value.Value is null) writer.WriteNullValue();
            else JsonSerializer.Serialize(writer, value.Value, options);
        }
    }
}
