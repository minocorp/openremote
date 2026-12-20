using OpenRemote.Core.Tests.Support;
using Openremote.Ui.V1;

namespace OpenRemote.Core.Tests;

public sealed class LabelsTests
{
    [Theory]
    [InlineData("en", "Computers")]
    [InlineData("ko", "컴퓨터")]
    public void A_label_comes_from_the_table_of_the_language_the_core_chose(string language, string label)
    {
        var store = new CoreStore(Repo.Strings);

        store.Receive(new FromCore { State = new AppState { Language = language } });

        Assert.Equal(language, store.Labels.Language);
        Assert.Equal(label, store.Labels.Label("home.title"));
    }

    [Fact]
    public void A_label_missing_from_the_table_shows_its_key()
    {
        Assert.Equal("home.title", new Labels(new NoStrings(), "en").Label("home.title"));
        Assert.Equal("no.such.key", new Labels(Repo.Strings, "en").Label("no.such.key"));
    }
}
