import Testing
@testable import OpenRemote

struct HomeGridTests {
    static func ending(_ title: String, remedy: Remedy) -> CardEnding {
        .with {
            $0.cause = .with {
                $0.title = title
                $0.remedy = remedy
            }
            $0.dismiss = .dismissSession(7)
        }
    }

    @Test("A card whose session ended with words calls them out unpressed and dismisses the session when closed")
    func cardEndingCallsOut() {
        let remedy = Remedy.with {
            $0.text = "Close"
            $0.send = .dismissSession(7)
        }
        let machine = Fixtures.machine { $0.ending = Self.ending("Someone at Mac mini ended the session", remedy: remedy) }
        let callout = CardCallout(machine, explaining: false)
        #expect(callout == CardCallout(callout: Callout(title: "Someone at Mac mini ended the session", remedy: remedy), close: .dismissSession(7)))
    }

    @Test("A card ending offers the button the core put on it")
    func cardEndingOffersItsButton() {
        let remedy = Remedy.with {
            $0.text = "Reconnect"
            $0.send = .connect("nMacMiniCNTRL")
        }
        let machine = Fixtures.machine { $0.ending = Self.ending("Lost the connection to Mac mini", remedy: remedy) }
        #expect(CardCallout(machine, explaining: true)?.callout.remedy == remedy)
    }

    @Test("A card's ending is called out before its problem")
    func endingComesBeforeProblem() {
        let machine = Fixtures.machine {
            $0.problem = .with { $0.title = "Mac mini changed its identity" }
            $0.ending = Self.ending("Lost the connection to Mac mini", remedy: Remedy())
        }
        #expect(CardCallout(machine, explaining: true)?.callout.title == "Lost the connection to Mac mini")
    }

    @Test("A card without an ending or a pressed problem calls nothing out")
    func plainCardCallsNothingOut() {
        #expect(CardCallout(Fixtures.machine(), explaining: true) == nil)
        #expect(CardCallout(Fixtures.machine(), explaining: false) == nil)
    }

    @Test("A card's problem is explained only after the card is pressed")
    func problemCalloutNeedsExplaining() {
        let machine = Fixtures.machine { $0.problem = .with { $0.title = "Remote access is turned off on Mac mini" } }
        #expect(CardCallout(machine, explaining: false) == nil)
        let callout = CardCallout(machine, explaining: true)
        #expect(callout == CardCallout(callout: Callout(title: "Remote access is turned off on Mac mini", remedy: nil), close: nil))
    }

    @Test("A hidden machine explains itself with the sentence and button the core attached")
    func hiddenMachineExplainsItself() {
        let remedy = Remedy.with {
            $0.text = "Copy Policy"
            $0.send = .copyGrant("nBuildBoxCNTRL")
        }
        let hidden = HiddenMachine.with {
            $0.title = "build-box needs one line in your Tailscale policy"
            $0.remedy = remedy
        }
        #expect(Callout(hidden) == Callout(title: "build-box needs one line in your Tailscale policy", remedy: remedy))
        var bare = hidden
        bare.clearRemedy()
        #expect(Callout(bare).remedy == nil)
    }

    @Test("Arrow keys move through the grid by one or by a row and stay inside it")
    func arrowKeysMoveThroughGrid() {
        let machines = ["a", "b", "c", "d", "e"]
        #expect(GridFocus.move(from: nil, key: .rightArrow, in: machines, columns: 3) == "a")
        #expect(GridFocus.move(from: "a", key: .rightArrow, in: machines, columns: 3) == "b")
        #expect(GridFocus.move(from: "a", key: .downArrow, in: machines, columns: 3) == "d")
        #expect(GridFocus.move(from: "d", key: .downArrow, in: machines, columns: 3) == "e")
        #expect(GridFocus.move(from: "a", key: .leftArrow, in: machines, columns: 3) == "a")
        #expect(GridFocus.move(from: "a", key: .rightArrow, in: [], columns: 3) == nil)
    }

    @Test("A single computer is selected from the start")
    func singleComputerIsSelected() {
        #expect(GridFocus.initial(["a"]) == "a")
        #expect(GridFocus.initial(["a", "b"]) == nil)
    }

    @Test("The column count follows the minimum card width")
    func columnsFollowMinimumWidth() {
        #expect(GridFocus.columns(width: 100) == 1)
        #expect(GridFocus.columns(width: 220) == 1)
        #expect(GridFocus.columns(width: 464) == 2)
        #expect(GridFocus.columns(width: 852) == 3)
    }
}
