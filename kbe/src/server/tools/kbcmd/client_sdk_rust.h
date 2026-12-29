#pragma once

#include "client_sdk.h"
#include <set>

namespace KBEngine {

class ClientSDKRust final : public ClientSDK
{
public:
	std::string name() const override { return "rust"; }
	bool validateDefinitions() const override;
	bool validateOutputPath(const std::string& path) const override;
	bool create(const std::string& path) override;

private:
	bool writeServerErrorDescrsModuleBegin() override;
	bool writeServerErrorDescrsModuleErrDescr(int, const std::string&, const std::string&) override;
	bool writeServerErrorDescrsModuleEnd() override;
	bool writeEngineMessagesModuleBegin() override;
	bool writeEngineMessagesModuleMessage(Network::ExposedMessageInfo&, COMPONENT_TYPE) override;
	bool writeEngineMessagesModuleEnd() override;
	bool writeEntityDefsModuleInitScript_ScriptModule(ScriptDefModule*) override;
	bool writeEntityDefsModuleInitScript_PropertyDescr(ScriptDefModule*, PropertyDescription*) override;
	bool writeEntityDefsModuleInitScript_MethodDescr(ScriptDefModule*, MethodDescription*, COMPONENT_TYPE) override;

	mutable std::string schema_;
	std::string definitions();
	std::string rustType(DataType* type);
	std::string types_, fields_, components_, callbacks_, base_, cell_;
	std::map<DataType*, std::string> emitted_;
	std::set<std::string> typeNames_, properties_, methods_[3];
};

}
