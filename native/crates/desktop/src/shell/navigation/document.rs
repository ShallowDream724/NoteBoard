use super::{Choice, Desktop, Target};
use crate::{
    navigation::{Destination, DestinationKind, RESULT_LIMIT, score, search_terms},
    session::View,
    tab::TabId,
};
use cpui::{IconName, Ui, Waker};

const RETURN_LABEL: &str = "返回跳转前的位置";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DocumentScope {
    pub tab: TabId,
    pub view: View,
    revision: u64,
}

pub(super) enum DocumentCommand {
    Jump(Destination),
    Return,
}

impl DocumentCommand {
    pub(super) fn icon(&self) -> IconName {
        match self {
            Self::Return => IconName::ArrowLeft,
            Self::Jump(destination) => match destination.kind {
                DestinationKind::Heading(_) => IconName::List,
                DestinationKind::Bookmark => IconName::Bookmark,
                _ => IconName::Code,
            },
        }
    }
}

impl Desktop {
    pub(super) fn document_navigation_scope(&self) -> Option<DocumentScope> {
        let tab = self.active_tab()?;
        let loaded = tab.ready()?;
        match tab.view {
            View::Note if loaded.note.is_some() && loaded.block.is_none() => {}
            View::Source if loaded.source.supports_symbol_navigation() => {}
            _ => return None,
        }
        Some(DocumentScope {
            tab: tab.id,
            view: tab.view,
            revision: loaded.source.revision(),
        })
    }

    pub(super) fn quick_document(
        &mut self,
        scope: Option<DocumentScope>,
        waker: Waker,
    ) -> (Vec<Choice>, Option<&'static str>) {
        let terms = search_terms(&self.navigation.query);
        let Some(scope) = scope else {
            return (
                Vec::new(),
                Some("当前文档没有可导航的标题、书签或代码符号。"),
            );
        };
        let Some(loaded) = self.tab_mut(scope.tab).and_then(|tab| tab.ready_mut()) else {
            return (Vec::new(), None);
        };
        let (hits, can_return, status) = match scope.view {
            View::Note => {
                let Some(note) = &mut loaded.note else {
                    return (Vec::new(), None);
                };
                let can_return = note.view.quick_return_available(scope.revision);
                let hits = note.view.quick_destinations(&note.document, scope.revision);
                let status = (hits.is_empty() && !can_return).then_some("当前正文没有标题或书签。");
                (hits, can_return, status)
            }
            View::Source => {
                let can_return = loaded.source.symbol_return_available();
                let (hits, status) = match loaded.source.document_symbols(waker) {
                    Ok(None) => (&[][..], Some("正在查找代码符号…")),
                    Err(()) => (&[][..], Some("无法读取代码符号。")),
                    Ok(Some(index)) if index.limited => {
                        (index.hits.as_slice(), Some("仅显示文件开头的代码符号。"))
                    }
                    Ok(Some(index)) if index.hits.is_empty() && !can_return => {
                        (&[][..], Some("当前文档没有代码符号。"))
                    }
                    Ok(Some(index)) => (index.hits.as_slice(), None),
                };
                (hits, can_return, status)
            }
            _ => return (Vec::new(), None),
        };
        let mut ranked = hits
            .iter()
            .filter_map(|hit| {
                let detail = hit.kind.detail(hit.line);
                score(&terms, &hit.label, &detail).map(|score| (score, hit, detail))
            })
            .collect::<Vec<_>>();
        if !terms.is_empty() {
            ranked.sort_by_key(|(score, _, _)| *score);
        }
        let mut choices = Vec::new();
        if can_return && score(&terms, RETURN_LABEL, "").is_some() {
            choices.push(Choice {
                label: RETURN_LABEL.into(),
                detail: String::new(),
                target: Target::Document(scope, DocumentCommand::Return),
            });
        }
        choices.extend(ranked.into_iter().take(RESULT_LIMIT - choices.len()).map(
            |(_, hit, detail)| Choice {
                label: hit.label.clone(),
                detail,
                target: Target::Document(scope, DocumentCommand::Jump(hit.clone())),
            },
        ));
        (choices, status)
    }

    pub(super) fn apply_document_navigation(
        &mut self,
        scope: DocumentScope,
        command: DocumentCommand,
        ui: &mut Ui<'_>,
    ) {
        if self.document_navigation_scope() != Some(scope) {
            return;
        }
        let Some(loaded) = self.tab_mut(scope.tab).and_then(|tab| tab.ready_mut()) else {
            return;
        };
        match (scope.view, command) {
            (View::Note, command) => {
                let Some(note) = &mut loaded.note else { return };
                match command {
                    DocumentCommand::Jump(hit) => note.view.quick_jump(
                        &note.document,
                        scope.revision,
                        loaded.source.caret(),
                        hit.range,
                    ),
                    DocumentCommand::Return => note.view.quick_return(scope.revision),
                }
            }
            (View::Source, command) => {
                match command {
                    DocumentCommand::Jump(hit) => loaded.source.jump_to_symbol(hit.range.start),
                    DocumentCommand::Return => {
                        loaded.source.return_from_symbol();
                    }
                }
                if let Some(diagram) = &mut loaded.diagram {
                    diagram.reveal_source();
                }
                self.focus_editor = true;
            }
            _ => return,
        }
        ui.request_repaint();
    }
}
