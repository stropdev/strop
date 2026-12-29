//! Both matches are exhaustive: independently evolving either enum (or adding
//! a field on either side) requires an explicit v1 conversion decision.
use strop_bridge::input as wire;
use strop_core::frontend_input as engine;

pub(super) trait Mirror {
    type Other;
    fn mirror(self) -> Self::Other;
}

/// Convert a frontend/engine `Input` into its `strop-bridge` wire representation (`BRIDGE-16`).
pub fn to_wire(input: engine::Input) -> wire::Input {
    input.mirror()
}
macro_rules! scalar { ($($ty:ty),*) => { $(impl Mirror for $ty { type Other=Self; fn mirror(self)->Self { self } })* }; }
scalar!(String, char, u8, u16, bool);
macro_rules! enum_impl {
    ($a:ident,$b:ident,$t:ident; [$($unit:ident),*] [$($tuple:ident),*]) => {
        impl Mirror for $a::$t {type Other=$b::$t;
        fn mirror(self)->Self::Other {match self { $($a::$t::$unit=>$b::$t::$unit,)* $($a::$t::$tuple(v)=>$b::$t::$tuple(v.mirror()),)* }} }
    };
}
macro_rules! enums { ($t:ident; $u:tt $v:tt) => { enum_impl!(wire,engine,$t;$u $v); enum_impl!(engine,wire,$t;$u $v); }; }
enums!(Input; [] [Key,Text,Paste,Mouse]);
enums!(KeyCode; [Escape,Enter,Backspace,Up,Down,Left,Right,Home,End,PageUp,PageDown,Tab,BackTab,Delete,Insert,Null,CapsLock,ScrollLock,NumLock,PrintScreen,Pause,Menu,KeypadBegin] [Char,Function,Media,Modifier]);
enums!(MediaKey; [Play,Pause,PlayPause,Reverse,Stop,FastForward,Rewind,TrackNext,TrackPrevious,Record,LowerVolume,RaiseVolume,MuteVolume] []);
enums!(ModifierKey; [LeftShift,LeftControl,LeftAlt,LeftSuper,LeftHyper,LeftMeta,RightShift,RightControl,RightAlt,RightSuper,RightHyper,RightMeta,IsoLevel3Shift,IsoLevel5Shift] []);
enums!(KeyKind; [Press,Repeat,Release] []);
enums!(Wheel; [Up,Down,Left,Right] []);
enums!(MouseButton; [Left,Middle,Right] []);
enums!(MouseKind; [] [Press,Drag,Release,Wheel]);
macro_rules! struct_impl { ($a:ident,$b:ident,$t:ident; $($field:ident),+) => {
    impl Mirror for $a::$t {type Other=$b::$t; fn mirror(self)->Self::Other { let $a::$t{$($field),+}=self; $b::$t{$($field:$field.mirror()),+} }}
}; }
macro_rules! structs { ($t:ident; $($field:ident),+) => {struct_impl!(wire,engine,$t;$($field),+);struct_impl!(engine,wire,$t;$($field),+);}; }
structs!(Modifiers; shift,control,alt,super_key,hyper,meta);
structs!(KeyState; keypad,caps_lock,num_lock);
structs!(KeyEvent; code,modifiers,kind,state);
structs!(MouseEvent; kind,column,row,modifiers,clicks);

#[cfg(test)]
mod tests {
    use super::*;
    use wire::*;
    fn check(input: Input) {
        let expected = serde_json::to_value(&input).unwrap();
        let translated = input.clone().mirror();
        assert_eq!(serde_json::to_value(&translated).unwrap(), expected);
        assert_eq!(translated.mirror(), input);
    }
    #[test]
    fn input_preserves_variant_and_every_field() {
        let modifiers = Modifiers {
            shift: true,
            control: true,
            super_key: true,
            ..Default::default()
        };
        check(Input::Text("日本語".into()));
        check(Input::Paste("a\nb".into()));
        for code in [
            KeyCode::Char('é'),
            KeyCode::Function(19),
            KeyCode::Media(MediaKey::MuteVolume),
            KeyCode::Modifier(ModifierKey::RightHyper),
            KeyCode::KeypadBegin,
        ] {
            for kind in [KeyKind::Press, KeyKind::Release, KeyKind::Repeat] {
                check(Input::Key(KeyEvent {
                    code,
                    modifiers,
                    kind,
                    state: KeyState {
                        keypad: true,
                        num_lock: false,
                        caps_lock: true,
                    },
                }));
            }
        }
        for kind in [
            MouseKind::Press(MouseButton::Left),
            MouseKind::Drag(MouseButton::Middle),
            MouseKind::Release(MouseButton::Right),
            MouseKind::Wheel(Wheel::Left),
        ] {
            check(Input::Mouse(MouseEvent {
                kind,
                column: 13,
                row: 27,
                modifiers,
                clicks: 3,
            }));
        }
    }
}
