use std::marker::PhantomData;
struct W<T>(PhantomData<T>);
trait FDebug {
    const Debug: bool = false;
}
impl<T> FDebug for W<T> {}
impl<T: std::fmt::Debug> W<T> {
    const Debug: bool = true;
}
trait FClone {
    const Clone: bool = false;
}
impl<T> FClone for W<T> {}
impl<T: Clone> W<T> {
    const Clone: bool = true;
}
trait FCopy {
    const Copy: bool = false;
}
impl<T> FCopy for W<T> {}
impl<T: Copy> W<T> {
    const Copy: bool = true;
}
trait FPartialEq {
    const PartialEq: bool = false;
}
impl<T> FPartialEq for W<T> {}
impl<T: PartialEq> W<T> {
    const PartialEq: bool = true;
}
trait FEq {
    const Eq: bool = false;
}
impl<T> FEq for W<T> {}
impl<T: Eq> W<T> {
    const Eq: bool = true;
}
trait FDefault {
    const Default: bool = false;
}
impl<T> FDefault for W<T> {}
impl<T: Default> W<T> {
    const Default: bool = true;
}
trait FHash {
    const Hash: bool = false;
}
impl<T> FHash for W<T> {}
impl<T: std::hash::Hash> W<T> {
    const Hash: bool = true;
}
trait FPartialOrd {
    const PartialOrd: bool = false;
}
impl<T> FPartialOrd for W<T> {}
impl<T: PartialOrd> W<T> {
    const PartialOrd: bool = true;
}
trait FOrd {
    const Ord: bool = false;
}
impl<T> FOrd for W<T> {}
impl<T: Ord> W<T> {
    const Ord: bool = true;
}
trait FSerialize {
    const Serialize: bool = false;
}
impl<T> FSerialize for W<T> {}
impl<T: serde::Serialize> W<T> {
    const Serialize: bool = true;
}
trait FDeserialize {
    const Deserialize: bool = false;
}
impl<T> FDeserialize for W<T> {}
impl<T: serde::de::DeserializeOwned> W<T> {
    const Deserialize: bool = true;
}
fn main() {
    {
        let mut s = String::new();
        if <W<basa_core::model::DocNode>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::DocNode>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::DocNode>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::DocNode>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::DocNode>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::DocNode>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::DocNode>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::DocNode>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::DocNode>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::DocNode>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::DocNode>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::DocNode: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::DocMark>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::DocMark>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::DocMark>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::DocMark>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::DocMark>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::DocMark>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::DocMark>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::DocMark>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::DocMark>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::DocMark>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::DocMark>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::DocMark: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::PageKind>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::PageKind>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::PageKind>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::PageKind>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::PageKind>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::PageKind>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::PageKind>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::PageKind>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::PageKind>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::PageKind>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::PageKind>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::PageKind: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::PropType>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::PropType>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::PropType>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::PropType>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::PropType>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::PropType>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::PropType>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::PropType>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::PropType>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::PropType>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::PropType>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::PropType: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::RelationDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::RelationDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::RelationDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::RelationDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::RelationDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::RelationDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::RelationDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::RelationDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::RelationDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::RelationDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::RelationDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::RelationDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::RollupDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::RollupDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::RollupDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::RollupDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::RollupDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::RollupDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::RollupDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::RollupDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::RollupDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::RollupDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::RollupDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::RollupDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::ChartY>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::ChartY>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::ChartY>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::ChartY>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::ChartY>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::ChartY>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::ChartY>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::ChartY>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::ChartY>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::ChartY>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::ChartY>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::ChartY: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::ChartDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::ChartDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::ChartDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::ChartDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::ChartDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::ChartDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::ChartDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::ChartDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::ChartDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::ChartDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::ChartDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::ChartDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::SelectOption>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::SelectOption>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::SelectOption>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::SelectOption>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::SelectOption>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::SelectOption>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::SelectOption>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::SelectOption>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::SelectOption>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::SelectOption>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::SelectOption>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::SelectOption: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::PropDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::PropDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::PropDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::PropDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::PropDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::PropDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::PropDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::PropDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::PropDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::PropDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::PropDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::PropDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::FilterRule>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::FilterRule>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::FilterRule>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::FilterRule>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::FilterRule>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::FilterRule>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::FilterRule>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::FilterRule>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::FilterRule>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::FilterRule>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::FilterRule>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::FilterRule: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::SortRule>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::SortRule>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::SortRule>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::SortRule>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::SortRule>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::SortRule>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::SortRule>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::SortRule>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::SortRule>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::SortRule>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::SortRule>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::SortRule: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::ViewDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::ViewDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::ViewDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::ViewDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::ViewDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::ViewDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::ViewDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::ViewDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::ViewDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::ViewDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::ViewDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::ViewDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::DatabaseDef>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::DatabaseDef>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::DatabaseDef>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::DatabaseDef>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::DatabaseDef>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::DatabaseDef>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::DatabaseDef>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::DatabaseDef>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::DatabaseDef>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::DatabaseDef>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::DatabaseDef>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::DatabaseDef: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::PropValue>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::PropValue>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::PropValue>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::PropValue>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::PropValue>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::PropValue>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::PropValue>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::PropValue>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::PropValue>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::PropValue>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::PropValue>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::PropValue: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::PageMeta>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::PageMeta>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::PageMeta>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::PageMeta>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::PageMeta>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::PageMeta>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::PageMeta>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::PageMeta>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::PageMeta>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::PageMeta>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::PageMeta>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::PageMeta: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::model::WorkspaceState>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::model::WorkspaceState>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::model::WorkspaceState>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::model::WorkspaceState>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::model::WorkspaceState>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::model::WorkspaceState>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::model::WorkspaceState>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::model::WorkspaceState>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::model::WorkspaceState>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::model::WorkspaceState>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::model::WorkspaceState>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::model::WorkspaceState: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::doc::DocError>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::doc::DocError>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::doc::DocError>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::doc::DocError>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::doc::DocError>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::doc::DocError>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::doc::DocError>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::doc::DocError>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::doc::DocError>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::doc::DocError>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::doc::DocError>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::doc::DocError: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::frontmatter::SplitFile>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::frontmatter::SplitFile>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::frontmatter::SplitFile: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::frontmatter_patch::Patched>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::frontmatter_patch::Patched>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::frontmatter_patch::Patched: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::page_file::PageSource>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::page_file::PageSource>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::page_file::PageSource>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::page_file::PageSource>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::page_file::PageSource>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::page_file::PageSource>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::page_file::PageSource>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::page_file::PageSource>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::page_file::PageSource>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::page_file::PageSource>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::page_file::PageSource>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::page_file::PageSource: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::page_file::ReadPage>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::page_file::ReadPage>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::page_file::ReadPage>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::page_file::ReadPage>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::page_file::ReadPage>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::page_file::ReadPage>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::page_file::ReadPage>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::page_file::ReadPage>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::page_file::ReadPage>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::page_file::ReadPage>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::page_file::ReadPage>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::page_file::ReadPage: {}", s);
    }
    {
        let mut s = String::new();
        if <W<basa_core::page_file::ReadProperty>>::Debug {
            s.push_str("Debug ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Clone {
            s.push_str("Clone ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Copy {
            s.push_str("Copy ");
        }
        if <W<basa_core::page_file::ReadProperty>>::PartialEq {
            s.push_str("PartialEq ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Eq {
            s.push_str("Eq ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Default {
            s.push_str("Default ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Hash {
            s.push_str("Hash ");
        }
        if <W<basa_core::page_file::ReadProperty>>::PartialOrd {
            s.push_str("PartialOrd ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Ord {
            s.push_str("Ord ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Serialize {
            s.push_str("Serialize ");
        }
        if <W<basa_core::page_file::ReadProperty>>::Deserialize {
            s.push_str("Deserialize ");
        }
        println!("basa_core::page_file::ReadProperty: {}", s);
    }
}
