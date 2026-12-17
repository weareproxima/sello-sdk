using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Nodes;
using Xunit;

namespace Sello.Tests;

public class CountryTests
{
    [Fact]
    public async Task ACountrysContentGoesAsADocumentsContent()
    {
        var fake = new FakePlatform();
        fake.On("GET", "/issuers/self", new FakePlatform.Answer(Json: FakePlatform.IssuerJson));
        fake.On("POST", "/documents", new FakePlatform.Answer(201, FakePlatform.Doc("ACCEPTED")));
        var factura = new SV.Factura
        {
            Identificacion = new SV.Identificacion { Version = 2, Ambiente = "00", TipoDte = "01", FecEmi = "2026-12-17" },
            Resumen = new SV.Resumen { TotalPagar = 121.50m },
        };
        await fake.Client().Documents.CreateAsync(new CreateDocument { Content = factura });
        var content = fake.Body(-1).GetProperty("content");
        // What the authority wants written goes as null; what Sello completes, not at all.
        Assert.Equal(JsonValueKind.Null, content.GetProperty("receptor").ValueKind);
        Assert.Equal(JsonValueKind.Null, content.GetProperty("identificacion").GetProperty("tipoContingencia").ValueKind);
        Assert.False(content.TryGetProperty("emisor", out _));
        Assert.False(content.GetProperty("identificacion").TryGetProperty("codigoGeneracion", out _));
        Assert.Equal("121.50", content.GetProperty("resumen").GetProperty("totalPagar").GetRawText());
    }

    // The web's forms (apps/api's testdata/forms), read and written again the
    // same: beside the SDK only in the monorepo.
    [Fact]
    public void TheWebsFormsFitTheTypes()
    {
        var forms = Path.Combine(Here(), "../../../../apps/api/internal/emission/infrastructure/adapters");
        var sv = new Dictionary<string, Type>
        {
            ["01"] = typeof(SV.Factura), ["03"] = typeof(SV.CreditoFiscal), ["04"] = typeof(SV.NotaRemision),
            ["05"] = typeof(SV.NotaCredito), ["06"] = typeof(SV.NotaDebito), ["07"] = typeof(SV.Retencion),
            ["08"] = typeof(SV.Liquidacion), ["09"] = typeof(SV.ContableLiquidacion), ["11"] = typeof(SV.FacturaExportacion),
            ["14"] = typeof(SV.SujetoExcluido), ["15"] = typeof(SV.Donacion),
        };
        var hn = new Dictionary<string, Type> { ["01"] = typeof(HN.Factura), ["06"] = typeof(HN.NotaCredito), ["07"] = typeof(HN.NotaDebito) };
        var cases = new (string Dir, Func<JsonNode, string> Code, Dictionary<string, Type> Types)[]
        {
            (Path.Combine(forms, "testdata/forms"), d => (string)d["identificacion"]!["tipoDte"]!, sv),
            (Path.Combine(forms, "hn/testdata/forms"), d => (string)d["tipoDocumento"]!, hn),
        };
        foreach (var (dir, code, types) in cases)
        {
            if (!Directory.Exists(dir)) return;
            foreach (var file in Directory.GetFiles(dir, "*.json"))
            {
                var text = File.ReadAllText(file);
                var want = JsonNode.Parse(text)!;
                var value = JsonSerializer.Deserialize(text, types[code(want)], SelloJson.Options)!;
                var got = JsonNode.Parse(JsonSerializer.Serialize(value, value.GetType(), SelloJson.Options))!;
                Assert.True(JsonNode.DeepEquals(want, got), $"{Path.GetFileName(file)}: {got.ToJsonString()}");
            }
        }
    }

    private static string Here([CallerFilePath] string path = "") => Path.GetDirectoryName(path)!;
}
