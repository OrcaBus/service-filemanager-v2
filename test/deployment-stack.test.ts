import { App } from 'aws-cdk-lib';
import { Match, Template } from 'aws-cdk-lib/assertions';
import {
  BETA_ENVIRONMENT,
  GAMMA_ENVIRONMENT,
  PROD_ENVIRONMENT,
} from '@orcabus/platform-cdk-constructs/deployment-stack-pipeline';
import { StageName } from '@orcabus/platform-cdk-constructs/shared-config/accounts';
import { getStackProps } from '../infrastructure/stage/config';
import { FileManagerV2Stack } from '../infrastructure/stage/deployment-stack';

const ENVIRONMENTS = { BETA: BETA_ENVIRONMENT, GAMMA: GAMMA_ENVIRONMENT, PROD: PROD_ENVIRONMENT };

const synth = (stage: StageName): Template => {
  // Like the CDK CLI, which adds a metadata resource to every stack.
  const app = new App({ analyticsReporting: true });
  const stack = new FileManagerV2Stack(app, `FileManagerV2Stack${stage}`, {
    ...getStackProps(stage),
    env: ENVIRONMENTS[stage],
  });
  return Template.fromStack(stack);
};

/** The logical ID of the resource of a type that matches properties. */
const logicalId = (template: Template, type: string, properties: object = {}): string => {
  const ids = Object.keys(template.findResources(type, { Properties: properties }));
  expect(ids).toHaveLength(1);
  return ids[0];
};

describe('BETA', () => {
  const beta = synth('BETA');
  const roleId = () =>
    logicalId(beta, 'AWS::IAM::Role', { RoleName: 'orcabus-file-manager-v2-query-role' });

  test('arm64 image function reads the test buckets', () => {
    const buckets = [1, 2, 3, 4, 5].map((n) => ({
      bucket: `filemanager-test-0${n}-042906701326-ap-southeast-2-an`,
      account: '042906701326',
    }));

    beta.resourceCountIs('AWS::Lambda::Function', 1);
    beta.hasResourceProperties('AWS::Lambda::Function', {
      PackageType: 'Image',
      Architectures: ['arm64'],
      MemorySize: 10240,
      Timeout: 30,
      Role: { 'Fn::GetAtt': [roleId(), 'Arn'] },
      Environment: { Variables: { FILEMANAGER_BUCKETS: JSON.stringify(buckets) } },
    });
  });

  test('the query role reads tables', () => {
    const statements = Object.values(
      beta.findResources('AWS::IAM::Policy', {
        Properties: { Roles: Match.arrayWith([{ Ref: roleId() }]) },
      })
    ).flatMap((policy) => policy.Properties.PolicyDocument.Statement);
    const actions = statements.flatMap((statement) => [statement.Action].flat());
    const [queryFunction] = Object.values(beta.findResources('AWS::Lambda::Function'));
    const logGroupId = queryFunction.Properties.LoggingConfig?.LogGroup?.Ref;
    const tableBucket = 'arn:aws:s3tables:ap-southeast-2:042906701326:bucket/aws-s3';

    expect(logGroupId).toBeDefined();
    expect(statements).toContainEqual(
      expect.objectContaining({
        Effect: 'Allow',
        Action: 's3tables:GetTableBucket',
        Resource: tableBucket,
      })
    );
    expect(statements).toContainEqual(
      expect.objectContaining({
        Effect: 'Allow',
        Action: ['s3tables:GetTable', 's3tables:GetTableMetadataLocation', 's3tables:GetTableData'],
        Resource: `${tableBucket}/table/*`,
      })
    );
    expect(actions.filter((action) => action.startsWith('s3:'))).toEqual([]);
    for (const statement of statements.filter((statement) =>
      [statement.Action].flat().some((action: string) => action.startsWith('logs:'))
    )) {
      expect(statement.Resource).toEqual({ 'Fn::GetAtt': [logGroupId, 'Arn'] });
    }
  });

  test('the API needs a JWT except for the schema', () => {
    const functionId = logicalId(beta, 'AWS::Lambda::Function');
    const integrationId = logicalId(beta, 'AWS::ApiGatewayV2::Integration', {
      IntegrationUri: { 'Fn::GetAtt': [functionId, 'Arn'] },
    });
    const target = { 'Fn::Join': ['', ['integrations/', { Ref: integrationId }]] };

    beta.resourceCountIs('AWS::ApiGatewayV2::Route', 2);
    beta.hasResourceProperties('AWS::ApiGatewayV2::Route', {
      RouteKey: 'GET /{proxy+}',
      AuthorizationType: 'JWT',
      Target: target,
    });
    beta.hasResourceProperties('AWS::ApiGatewayV2::Route', {
      RouteKey: 'GET /schema/{proxy+}',
      AuthorizationType: 'NONE',
      Target: target,
    });
  });
});

describe.each(['GAMMA', 'PROD'] as const)('%s', (stage) => {
  test('has no query API', () => {
    const template = synth(stage);

    template.resourceCountIs('AWS::Lambda::Function', 0);
    template.resourceCountIs('AWS::ApiGatewayV2::Api', 0);
  });
});
