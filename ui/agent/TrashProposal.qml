import QtQuick
import qs.Commons
import qs.Ui

// A trash proposal is a review card. The model only recorded the IDs it saw in
// a search; the owner still presses the button, and the normal account action
// performs the reversible move under the app's own account routing.
Rectangle {
  id: root
  required property color textColor
  required property color accentColor
  required property color dimColor
  required property color popupBorderColor
  required property string panelFontFamily
  property var proposal: ({})
  property bool done: false
  signal trashRequested(var proposal)

  readonly property var rows: proposal.rows || []
  readonly property int count: rows.length
  readonly property int shown: Math.min(count, 8)
  readonly property bool applicable: proposal.applicable === true

  objectName: "agent-trash-proposal"
  width: parent ? parent.width : 0
  height: content.implicitHeight + Style.space(24)
  color: Style.normalFillFor(root.textColor, root.accentColor)
  border.color: root.popupBorderColor
  radius: Style.space(6)

  Column {
    id: content
    x: Style.space(12); y: Style.space(12)
    width: parent.width - Style.space(24)
    spacing: Style.space(8)

    Text {
      objectName: "agent-trash-title"
      width: parent.width
      text: done ? "Moved " + root.count + (root.count === 1 ? " message" : " messages") + " to Trash"
        : "Move " + root.count + (root.count === 1 ? " message" : " messages") + " to Trash"
      textFormat: Text.PlainText
      wrapMode: Text.Wrap
      color: root.textColor
      font.family: root.panelFontFamily
      font.bold: true
      font.pixelSize: Style.font.bodySmall
    }
    Text {
      objectName: "agent-trash-note"
      width: parent.width
      text: "Nothing has been moved yet. Trashed mail stays recoverable from Trash."
      visible: !root.done
      textFormat: Text.PlainText
      wrapMode: Text.Wrap
      color: root.dimColor
      font.family: root.panelFontFamily
      font.pixelSize: Style.font.caption
    }
    Repeater {
      model: root.shown
      Text {
        required property int index
        width: content.width
        text: "• " + String(root.rows[index].from || "") + " — " + String(root.rows[index].subject || "")
          + " (" + String(root.rows[index].date || "").slice(0, 10) + ")"
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: root.textColor
        font.family: root.panelFontFamily
        font.pixelSize: Style.font.caption
      }
    }
    Text {
      width: parent.width
      visible: root.count > root.shown
      text: "and " + (root.count - root.shown) + " more"
      textFormat: Text.PlainText
      color: root.dimColor
      font.family: root.panelFontFamily
      font.pixelSize: Style.font.caption
    }
    Button {
      objectName: "agent-trash-apply"
      text: root.done ? "Moved to Trash" : "Move to Trash"
      visible: !root.done
      foreground: root.textColor; accent: root.accentColor
      fontFamily: root.panelFontFamily; bordered: true
      enabled: root.applicable && root.count > 0
      onClicked: root.trashRequested(root.proposal)
    }
    Text {
      objectName: "agent-trash-error"
      width: parent.width
      visible: !root.applicable && !root.done
      text: "This list is no longer ready to apply. Search again to refresh it."
      textFormat: Text.PlainText
      wrapMode: Text.Wrap
      color: root.dimColor
      font.family: root.panelFontFamily
      font.pixelSize: Style.font.caption
    }
  }
}
