using System.Text.RegularExpressions;
using OpenRemote.Core.Tests.Support;

namespace OpenRemote.Core.Tests;

public sealed partial class StringTests
{
    public static TheoryData<string> Languages => [.. Repo.Languages];

    [Fact]
    public void There_is_a_string_table_for_every_language_the_core_writes()
    {
        Assert.Equal(Repo.Languages.Order(), Repo.Strings.Languages.Order());
    }

    [Fact]
    public void Both_languages_have_the_same_keys()
    {
        Assert.Equal(Repo.Strings.Keys("en").Order(), Repo.Strings.Keys("ko").Order());
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void Every_label_the_app_names_exists(string language)
    {
        var keys = LabelsNamedByTheApp();

        Assert.NotEmpty(keys);
        Assert.All(keys, key => Assert.NotNull(Repo.Strings.Find(language, key)));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void Every_label_the_app_names_is_fixed_words_without_placeholders(string language)
    {
        Assert.All(LabelsNamedByTheApp(), key => Assert.DoesNotContain("{", Repo.Strings.Find(language, key) ?? "", StringComparison.Ordinal));
    }

    private static List<string> LabelsNamedByTheApp() =>
        Directory.EnumerateFiles(Repo.App, "*.*", SearchOption.AllDirectories)
            .Where(path => path.EndsWith(".cs", StringComparison.Ordinal) || path.EndsWith(".xaml", StringComparison.Ordinal))
            .Where(path => !path.Contains($"{Path.DirectorySeparatorChar}generated{Path.DirectorySeparatorChar}", StringComparison.Ordinal))
            .Where(path => !path.Contains($"{Path.DirectorySeparatorChar}obj{Path.DirectorySeparatorChar}", StringComparison.Ordinal))
            .SelectMany(path => LabelCall().Matches(File.ReadAllText(path)).Select(match => match.Groups[1].Value))
            .Distinct()
            .ToList();

    [GeneratedRegex("""Label\(['"]([a-z0-9_.]+)['"]\)""")]
    private static partial Regex LabelCall();
}
